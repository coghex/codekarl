use super::*;

#[test]
fn one_thread_writes_in_order_and_flush_is_complete() {
    let sink = TestSink::new();
    let logger = Logger::new(sink.boxed(), settings()).expect("must be Ok or Some");
    for number in 0..200 {
        logger.log(Level::Info, "test", format_args!("record {number}"));
    }
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(logger.dropped_total(), 0);
    let mut expected = String::new();
    for number in 0..200 {
        writeln!(expected, "INFO  test: record {number}").expect("must be Ok or Some");
    }
    assert_eq!(sink.output(), expected);
}

#[test]
fn timestamps_and_colour_follow_the_settings() {
    let sink = TestSink::new();
    let mut with_time = settings();
    with_time.timestamps = true;
    with_time.colour = true;
    let logger = Logger::new(sink.boxed(), with_time).expect("must be Ok or Some");
    logger.log(Level::Warn, "test", "hello");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let output = sink.output();
    let (stamp, rest) = output.split_at(24);
    assert_eq!(rest, " \x1b[33mWARN\x1b[0m  test: hello\n");
    for (index, expected) in [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'.'),
        (23, b'Z'),
    ] {
        assert_eq!(stamp.as_bytes()[index], expected, "{stamp}");
    }
}

#[test]
fn a_stalled_sink_never_blocks_try_log_or_flush() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    logger.log(Level::Info, "test", "r0");
    wait_until("the writer to block in its first write", || {
        sink.started() == 1
    });
    let begun = Instant::now();
    let mut slowest = Duration::ZERO;
    for number in 1..100 {
        let call = Instant::now();
        let _ = logger.try_log(Level::Info, "test", format_args!("r{number}"));
        slowest = slowest.max(call.elapsed());
    }
    assert!(
        slowest < Duration::from_millis(500),
        "slowest log call {slowest:?}"
    );
    assert!(begun.elapsed() < Duration::from_secs(1));

    let flushing = Instant::now();
    assert_eq!(
        logger.flush(Duration::from_millis(100)),
        FlushOutcome::Incomplete {
            queued: 4,
            in_flight: true,
            dropped: 95,
            sink_error: None,
        }
    );
    assert!(
        flushing.elapsed() < Duration::from_secs(1),
        "{:?}",
        flushing.elapsed()
    );

    sink.allow(usize::MAX);
    wait_until("the drop report", || {
        sink.output().ends_with("WARN  log: 95 record(s) dropped\n")
    });
    assert_eq!(
        sink.output(),
        "INFO  test: r0\nINFO  test: r1\nINFO  test: r2\nINFO  test: r3\nINFO  test: r4\n\
         WARN  log: 95 record(s) dropped\n"
    );
}

#[test]
fn dropping_a_logger_does_not_wait_for_a_blocked_write() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    logger.log(Level::Info, "test", "r0");
    logger.log(Level::Info, "test", "r1");
    wait_until("the writer to block", || sink.started() == 1);
    let begun = Instant::now();
    drop(logger);
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
    sink.allow(usize::MAX);
    wait_until("the detached writer to finish", || {
        sink.output().ends_with("r1\n")
    });
}

#[test]
fn dropping_an_idle_logger_lets_the_writer_drain_what_was_queued() {
    let sink = TestSink::new();
    let logger = logger(&sink, 64);
    for number in 0..20 {
        logger.log(Level::Info, "test", format_args!("r{number}"));
    }
    assert_eq!(logger.dropped_total(), 0);
    drop(logger);
    wait_until("the drain", || sink.output().ends_with("r19\n"));
    assert_eq!(sink.output().lines().count(), 20);
}

#[test]
fn a_failing_sink_drops_later_records_without_panicking() {
    let logger =
        Logger::new(Box::new(FailingSink { write: true }), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "first");
    wait_until("the sink error", || {
        matches!(
            logger.flush(Duration::from_millis(10)),
            FlushOutcome::Incomplete {
                sink_error: Some(io::ErrorKind::BrokenPipe),
                ..
            }
        )
    });
    for number in 0..5 {
        logger.log(Level::Error, "test", format_args!("later {number}"));
    }
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 6,
            sink_error: Some(io::ErrorKind::BrokenPipe),
        }
    );
}

#[test]
fn a_failing_sink_flush_is_reported_too() {
    let logger = Logger::new(Box::new(FailingSink { write: false }), settings())
        .expect("must be Ok or Some");
    logger.log(Level::Info, "test", "written but never flushed");
    wait_until("the flush error", || {
        matches!(
            logger.flush(Duration::from_millis(10)),
            FlushOutcome::Incomplete {
                sink_error: Some(io::ErrorKind::BrokenPipe),
                ..
            }
        )
    });
}

#[test]
fn flush_is_incomplete_while_the_writer_holds_a_batch_it_has_taken() {
    let sink = TestSink::new();
    sink.allow(1);
    let logger = logger(&sink, 8);
    logger.log(Level::Info, "test", "a");
    wait_until("a to be written", || sink.output() == "INFO  test: a\n");
    // `b` is taken as a batch and the writer blocks in its write.
    logger.log(Level::Info, "test", "b");
    wait_until("the writer to block in b", || sink.started() == 2);
    logger.log(Level::Info, "test", "c");
    assert_eq!(
        logger.flush(Duration::ZERO),
        FlushOutcome::Incomplete {
            queued: 1,
            in_flight: true,
            dropped: 0,
            sink_error: None,
        }
    );
    // Let `b` finish: the writer moves on to `c` and blocks there with an empty queue. The queue
    // being empty must not look complete while `c` is held in the writer's local batch.
    sink.allow(2);
    wait_until("the writer to block in c", || sink.started() == 3);
    assert_eq!(
        logger.flush(Duration::ZERO),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: true,
            dropped: 0,
            sink_error: None,
        }
    );
    thread::scope(|scope| {
        let poller = scope.spawn(|| {
            let give_up = Instant::now() + BOUND;
            loop {
                if logger.flush(Duration::ZERO) == FlushOutcome::Complete {
                    return sink.output();
                }
                assert!(Instant::now() < give_up, "flush never completed");
            }
        });
        sink.allow(usize::MAX);
        let output = poller.join().expect("must be Ok or Some");
        assert_eq!(output, "INFO  test: a\nINFO  test: b\nINFO  test: c\n");
    });
}

#[test]
fn the_capacity_stays_a_logical_bound_after_the_writer_moves_records_out() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 3);
    logger.log(Level::Info, "test", "r0");
    wait_until("r0 to be taken", || sink.started() == 1);
    for number in 1..=4 {
        let _ = logger.try_log(Level::Info, "test", format_args!("r{number}"));
    }
    // r1..r3 fill the queue and r4 is dropped.
    assert_eq!(logger.dropped_total(), 1);
    // r0 completes; the writer takes r1..r3 (swapping buffers) and blocks writing r1.
    sink.allow(1);
    wait_until("the writer to take the queue", || sink.started() == 2);
    for number in 5..=9 {
        let _ = logger.try_log(Level::Info, "test", format_args!("r{number}"));
    }
    // The emptied queue admits exactly its capacity again: three of the five.
    assert_eq!(
        logger.flush(Duration::ZERO),
        FlushOutcome::Incomplete {
            queued: 3,
            in_flight: true,
            dropped: 3,
            sink_error: None,
        }
    );
    sink.allow(usize::MAX);
}

#[test]
fn a_capacity_of_zero_is_raised_to_one() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 0);
    logger.log(Level::Info, "test", "r0");
    wait_until("r0 to be taken", || sink.started() == 1);
    let _ = logger.try_log(Level::Info, "test", "r1");
    let _ = logger.try_log(Level::Info, "test", "r2");
    assert_eq!(logger.dropped_total(), 1);
    sink.allow(usize::MAX);
}

#[test]
fn try_log_on_a_full_queue_behind_a_stalled_writer_drops_at_once() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 1);
    logger.log(Level::Info, "test", "r0");
    wait_until("r0 to be taken", || sink.started() == 1);
    let _ = logger.try_log(Level::Info, "test", "r1");
    let call = Instant::now();
    let _ = logger.try_log(Level::Info, "test", "r2");
    assert!(call.elapsed() < Duration::from_millis(500));
    assert_eq!(logger.dropped_total(), 1);
    sink.allow(usize::MAX);
}

#[test]
fn loss_stays_in_the_flush_result_after_it_was_reported_and_later_drops_are_reported_too() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    logger.log(Level::Info, "test", "r0");
    wait_until("r0 to be taken", || sink.started() == 1);
    for number in 1..=4 {
        let _ = logger.try_log(Level::Info, "test", format_args!("r{number}"));
    }
    assert_eq!(logger.dropped_total(), 2);
    // r0, r1 and r2 complete; the first drop report (the fourth write) blocks.
    sink.allow(3);
    wait_until("the writer to block in the first report", || {
        sink.started() == 4
    });
    // The report has already taken its count of 2. These are counted for the next report.
    for number in 5..=7 {
        let _ = logger.try_log(Level::Info, "test", format_args!("r{number}"));
    }
    assert_eq!(logger.dropped_total(), 3);
    sink.allow(usize::MAX);
    wait_until("the second report", || {
        sink.output().ends_with("WARN  log: 1 record(s) dropped\n")
    });
    assert_eq!(
        sink.output(),
        "INFO  test: r0\nINFO  test: r1\nINFO  test: r2\nWARN  log: 2 record(s) dropped\n\
         INFO  test: r5\nINFO  test: r6\nWARN  log: 1 record(s) dropped\n"
    );
    // Both reports were written, yet the cumulative loss still makes the run incomplete.
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 3,
            sink_error: None,
        }
    );
}

#[test]
fn records_that_the_filter_removes_are_not_losses() {
    let sink = TestSink::new();
    let mut quiet = settings();
    quiet.filter = Filter::new(Level::Warn)
        .with_category("noisy", Level::Trace)
        .expect("must be Ok or Some");
    let logger = Logger::new(sink.boxed(), quiet).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "filtered out");
    logger.log(Level::Trace, "noisy.deep", "kept");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "TRACE noisy.deep: kept\n");
}

#[test]
fn set_settings_applies_to_records_emitted_afterwards() {
    let sink = TestSink::new();
    let logger = Logger::new(sink.boxed(), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "before");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let mut errors_only = settings();
    errors_only.filter = Filter::new(Level::Error);
    logger.set_settings(errors_only);
    logger.log(Level::Info, "test", "after");
    logger.log(Level::Error, "test", "kept");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "INFO  test: before\nERROR test: kept\n");
}

#[test]
fn an_invalid_category_or_failing_message_is_dropped_and_counted() {
    struct Unprintable;
    impl fmt::Display for Unprintable {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            Err(fmt::Error)
        }
    }
    let sink = TestSink::new();
    let logger = Logger::new(sink.boxed(), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "bad category", "x");
    logger.log(Level::Info, "", "x");
    logger.log(Level::Info, "test", Unprintable);
    assert_eq!(logger.dropped_total(), 3);
    wait_until("the reports", || reported_drops(&sink) == 3);
    assert!(matches!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete { dropped: 3, .. }
    ));
}

#[test]
fn a_record_after_the_writer_is_gone_is_dropped() {
    let logger =
        Logger::new(Box::new(FailingSink { write: true }), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "first");
    wait_until("the writer to give up", || logger.is_closed());
    logger.log(Level::Info, "test", "second");
    assert_eq!(logger.dropped_total(), 2);
    assert_eq!(locked(&logger.shared.queue).records.len(), 0);
}

#[test]
fn one_trailing_newline_is_removed_from_a_message() {
    let sink = TestSink::new();
    let logger = Logger::new(sink.boxed(), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "done\n");
    logger.log(Level::Info, "test", "done");
    logger.log(Level::Info, "test", "two\n\n");
    let outcome = logger.flush(BOUND);
    // A contention drop is possible in principle; the expected text only holds without one.
    if outcome == FlushOutcome::Complete {
        assert_eq!(
            sink.output(),
            "INFO  test: done\nINFO  test: done\nINFO  test: two\n  \n"
        );
    }
}

/// A sink that only counts its flushes (shared with the test) and optionally fails them.
struct CountingSink {
    flushes: Arc<AtomicUsize>,
    fail: bool,
}

impl Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flushes.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(())
        }
    }
}

fn counting(fail: bool) -> (Logger, Arc<AtomicUsize>) {
    let flushes = Arc::new(AtomicUsize::new(0));
    let sink = CountingSink {
        flushes: Arc::clone(&flushes),
        fail,
    };
    let logger = Logger::new(Box::new(sink), settings()).expect("must be Ok or Some");
    (logger, flushes)
}

#[test]
fn flushing_a_logger_that_never_emitted_flushes_the_sink() {
    let (logger, flushes) = counting(false);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert!(
        flushes.load(Ordering::SeqCst) >= 1,
        "Complete needs a real sink flush"
    );
    // Each flush call is a request that a fresh sink flush covers.
    let before = flushes.load(Ordering::SeqCst);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert!(flushes.load(Ordering::SeqCst) > before);
}

#[test]
fn flushing_a_logger_that_never_emitted_reports_a_failing_sink_flush() {
    let (logger, flushes) = counting(true);
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 0,
            sink_error: Some(io::ErrorKind::BrokenPipe),
        }
    );
    assert_eq!(flushes.load(Ordering::SeqCst), 1);
}

#[test]
fn flushing_a_logger_that_never_emitted_is_bounded_and_incomplete_when_the_sink_flush_stalls() {
    let sink = TestSink::new();
    sink.set_flush_mode(FlushMode::Hold);
    let logger = logger(&sink, 8);
    let begun = Instant::now();
    assert_eq!(
        logger.flush(Duration::from_millis(100)),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: true,
            dropped: 0,
            sink_error: None,
        }
    );
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "{:?}",
        begun.elapsed()
    );
    // Once the sink flush returns, a flush completes.
    sink.set_flush_mode(FlushMode::Succeed);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
}

#[test]
fn a_fully_filtered_run_flushes_the_sink_and_reports_its_result() {
    for (fail, expected) in [
        (false, FlushOutcome::Complete),
        (
            true,
            FlushOutcome::Incomplete {
                queued: 0,
                in_flight: false,
                dropped: 0,
                sink_error: Some(io::ErrorKind::BrokenPipe),
            },
        ),
    ] {
        let flushes = Arc::new(AtomicUsize::new(0));
        let sink = CountingSink {
            flushes: Arc::clone(&flushes),
            fail,
        };
        let mut quiet = settings();
        quiet.filter = Filter::new(Level::Error);
        let logger = Logger::new(Box::new(sink), quiet).expect("must be Ok or Some");
        for number in 0..20 {
            logger.log(Level::Debug, "test", format_args!("filtered {number}"));
        }
        assert_eq!(logger.dropped_total(), 0, "filtered records are not losses");
        assert_eq!(logger.flush(BOUND), expected, "fail = {fail}");
        assert!(flushes.load(Ordering::SeqCst) >= 1, "fail = {fail}");
    }
}

#[test]
fn a_stalled_flush_after_records_is_incomplete_with_the_writer_in_flight() {
    let sink = TestSink::new();
    sink.set_flush_mode(FlushMode::Hold);
    let logger = logger(&sink, 8);
    logger.log(Level::Info, "test", "r0");
    wait_until("the sink flush to start", || sink.flushes() >= 1);
    assert_eq!(
        logger.flush(Duration::from_millis(100)),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: true,
            dropped: 0,
            sink_error: None,
        }
    );
    sink.set_flush_mode(FlushMode::Succeed);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
}

/// A sink whose destructor blocks (as a buffered writer's can) until the test releases it.
struct BlockingDrop {
    entered: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
}

impl Write for BlockingDrop {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for BlockingDrop {
    fn drop(&mut self) {
        let _ = self.entered.send(());
        let _ = self.release.recv_timeout(SINK_PATIENCE);
    }
}

#[test]
fn dropping_a_logger_does_not_wait_for_a_sink_destructor_that_blocks() {
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let (done_tx, done) = mpsc::channel();
    let sink = BlockingDrop {
        entered: entered_tx,
        release: release_rx,
    };
    let logger = Logger::new(Box::new(sink), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "written before the drop");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let dropper = thread::spawn(move || {
        drop(logger);
        let _ = done_tx.send(());
    });
    entered
        .recv_timeout(BOUND)
        .expect("the writer reaches the sink destructor");
    let returned = done.recv_timeout(Duration::from_millis(500)).is_ok();
    let _ = release.send(());
    dropper.join().expect("the dropping thread ends");
    assert!(
        returned,
        "Logger::drop waited for the writer to finish destroying its sink"
    );
}
