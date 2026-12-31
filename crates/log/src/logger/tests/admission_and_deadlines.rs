use super::*;

#[test]
fn eight_threads_lose_nothing_and_every_record_appears_once_in_order() {
    const THREADS: usize = 8;
    const PER_THREAD: usize = 10_000;
    let sink = TestSink::new();
    let logger = Logger::new(sink.boxed(), settings()).expect("must be Ok or Some");
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _rescue = WakeWaiters(&logger);
        for thread_number in 0..THREADS {
            scope.spawn({
                let logger = &logger;
                let done = done.clone();
                move || {
                    for number in 0..PER_THREAD {
                        logger.log(
                            Level::Info,
                            "worker",
                            format_args!("{thread_number} {number}"),
                        );
                    }
                    done.send(()).expect("the test is listening");
                }
            });
        }
        for _ in 0..THREADS {
            finished
                .recv_timeout(Duration::from_secs(60))
                .expect("every emitter finishes");
        }
    });
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(logger.dropped_total(), 0);
    let output = sink.output();
    let mut next = [0_usize; THREADS];
    let mut written = 0_usize;
    for line in output.lines() {
        let body = line
            .strip_prefix("INFO  worker: ")
            .unwrap_or_else(|| panic!("not a whole record: {line:?}"));
        let (thread_number, number) = body.split_once(' ').expect("a thread and a number");
        let (thread_number, number): (usize, usize) = (
            thread_number.parse().expect("a number"),
            number.parse().expect("a number"),
        );
        assert_eq!(number, next[thread_number], "{line}");
        next[thread_number] += 1;
        written += 1;
    }
    assert_eq!(written, THREADS * PER_THREAD);
    assert_eq!(next, [PER_THREAD; THREADS]);
}

#[test]
fn two_records_back_to_back_on_a_fresh_logger_are_never_lost() {
    // The CK-42 burst: the second record used to be lost about once in 1,000 runs.
    for run in 0..2_000 {
        let logger = Logger::new(Box::new(io::sink()), settings()).expect("must be Ok or Some");
        logger.log(Level::Info, "test", "first");
        logger.log(Level::Info, "test", "second");
        assert_eq!(
            logger.flush(Duration::from_secs(1)),
            FlushOutcome::Complete,
            "run {run}"
        );
        assert_eq!(logger.dropped_total(), 0, "run {run}");
    }
}

#[test]
fn a_full_queue_makes_log_wait_and_nothing_is_lost() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _wake = WakeWaiters(&logger);
        let release = Release(sink.clone());
        scope.spawn({
            let logger = &logger;
            move || {
                for number in 0..10 {
                    logger.log(Level::Info, "test", format_args!("r{number}"));
                }
                done.send(()).expect("the test is listening");
            }
        });
        // The writer holds at most 4 records and the queue 4: ten cannot all be admitted, so the
        // emitter reaches the space wait with the queue full.
        next_probe(&probes, is_space_wait);
        assert_eq!(logger.dropped_total(), 0);
        assert!(finished.try_recv().is_err(), "it is still waiting");
        drop(release);
        finished
            .recv_timeout(BOUND)
            .expect("the emitter finishes once there is room");
    });
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let mut expected = String::new();
    for number in 0..10 {
        writeln!(expected, "INFO  test: r{number}").expect("must be Ok or Some");
    }
    assert_eq!(sink.output(), expected);
    assert_eq!(logger.dropped_total(), 0);
}

#[test]
fn flush_stays_bounded_while_an_emitter_waits_for_space() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 4);
    let probes = logger.probes();
    thread::scope(|scope| {
        let _wake = WakeWaiters(&logger);
        let _release = Release(sink.clone());
        scope.spawn(|| {
            for number in 0..10 {
                logger.log(Level::Info, "test", format_args!("r{number}"));
            }
        });
        next_probe(&probes, is_space_wait);
        let begun = Instant::now();
        assert_eq!(
            logger.flush(Duration::from_millis(100)),
            FlushOutcome::Incomplete {
                queued: 4,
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
    });
}

#[test]
fn log_waits_for_the_settings_lock_and_is_admitted_after_it_is_released() {
    let sink = TestSink::new();
    let logger = logger(&sink, 8);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let held = logger.hold_settings();
        scope.spawn({
            let logger = &logger;
            move || {
                logger.log(Level::Info, "test", "waited");
                done.send(()).expect("the test is listening");
            }
        });
        next_probe(&probes, |probe| probe == Probe::SettingsContended);
        // The emitter cannot proceed while the lock is held: nothing was admitted or lost.
        assert_eq!(logger.dropped_total(), 0);
        assert!(sink.output().is_empty());
        assert!(finished.try_recv().is_err(), "it is still waiting");
        drop(held);
        finished
            .recv_timeout(BOUND)
            .expect("the emitter finishes after the release");
    });
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "INFO  test: waited\n");
    assert_eq!(logger.dropped_total(), 0);
}

#[test]
fn log_waits_for_the_queue_lock_and_is_admitted_after_it_is_released() {
    let sink = TestSink::new();
    let logger = logger(&sink, 8);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let held = logger.hold_queue();
        scope.spawn({
            let logger = &logger;
            move || {
                logger.log(Level::Info, "test", "waited");
                done.send(()).expect("the test is listening");
            }
        });
        next_probe(&probes, |probe| probe == Probe::QueueContended);
        // The emitter cannot proceed while the lock is held: nothing was admitted or lost.
        assert_eq!(logger.dropped_total(), 0);
        assert_eq!(held.records.len(), 0, "nothing was admitted past the lock");
        assert!(finished.try_recv().is_err(), "it is still waiting");
        drop(held);
        finished
            .recv_timeout(BOUND)
            .expect("the emitter finishes after the release");
    });
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "INFO  test: waited\n");
    assert_eq!(logger.dropped_total(), 0);
}

#[test]
fn a_sink_failure_wakes_every_space_waiter_and_counts_each_record_once() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _wake = WakeWaiters(&logger);
        let _release = Release(sink.clone());
        // r0 is in the writer's hands (its write is held); r1 and r2 fill the queue.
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
        // The held write fails: no later write succeeds, yet all three waiters must return.
        sink.fail_writes();
        for _ in 0..3 {
            finished
                .recv_timeout(BOUND)
                .expect("a waiter returns after the failure");
        }
        // Counted once each: r0 (failed write), r1 and r2 (queued), w0..w2 (waiting).
        assert_eq!(
            logger.flush(BOUND),
            FlushOutcome::Incomplete {
                queued: 0,
                in_flight: false,
                dropped: 6,
                sink_error: Some(io::ErrorKind::BrokenPipe),
            }
        );
        // A later caller finds the queue closed and drops at once.
        let begun = Instant::now();
        logger.log(Level::Info, "test", "late");
        assert!(begun.elapsed() < Duration::from_millis(500));
        assert_eq!(logger.dropped_total(), 7);
        assert!(sink.output().is_empty(), "no write ever succeeded");
    });
}

#[test]
fn log_within_drops_a_record_at_its_deadline_when_the_queue_stays_full() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    let _release = stalled_and_full(&sink, &logger, 2);
    let deadline = ahead(Duration::from_millis(50));
    let admission = logger.log_within(Level::Info, "test", "too late", deadline);
    let returned = Instant::now();
    assert_eq!(admission, Admission::Dropped);
    assert!(
        returned >= deadline,
        "it must not give up before its deadline"
    );
    assert!(
        returned < deadline + Duration::from_millis(500),
        "{:?} past the deadline",
        returned - deadline
    );
    assert!(
        probes.try_iter().any(|probe| probe == Probe::SpacePoll),
        "it polled for space before giving up"
    );
    assert_eq!(logger.dropped_total(), 1);
}

#[test]
fn log_within_is_queued_when_space_is_freed_before_its_deadline() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    thread::scope(|scope| {
        let release = stalled_and_full(&sink, &logger, 2);
        let deadline = ahead(Duration::from_secs(30));
        let emitter = scope.spawn({
            let logger = &logger;
            move || logger.log_within(Level::Info, "test", "in time", deadline)
        });
        next_probe(&probes, |probe| probe == Probe::SpacePoll);
        drop(release);
        let admission = emitter.join().expect("the emitter finishes");
        assert_eq!(admission, Admission::Queued);
        assert!(Instant::now() < deadline);
    });
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert!(sink.output().ends_with("INFO  test: in time\n"));
    assert_eq!(logger.dropped_total(), 0);
}

/// Runs `log_within` on another thread with `deadline_in` to go while `guard` keeps a lock held; the
/// result must arrive while the lock is still held, and not before the deadline.
///
/// The helper owns the guard and holds it inside the scope body, so that a failed assertion (for
/// instance a regression that makes `log_within` block on the lock) unwinds through the body and
/// drops the guard before the scope joins the blocked thread: the test then fails in about the
/// receive bound instead of waiting for a join that nothing could end.
fn log_within_while_held<G>(logger: &Logger, deadline_in: Duration, guard: G) {
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _held = guard;
        let deadline = ahead(deadline_in);
        scope.spawn(move || {
            let admission = logger.log_within(Level::Info, "test", "held", deadline);
            done.send((admission, Instant::now()))
                .expect("the test is listening");
        });
        let (admission, returned) = finished
            .recv_timeout(BOUND)
            .expect("log_within must return while the lock is still held");
        assert_eq!(admission, Admission::Dropped);
        assert!(
            returned >= deadline,
            "it must not give up before its deadline"
        );
        assert!(
            returned < deadline + Duration::from_millis(500),
            "{:?} past the deadline",
            returned - deadline
        );
    });
    assert_eq!(logger.dropped_total(), 1);
}

#[test]
fn log_within_drops_at_its_deadline_while_the_queue_lock_stays_held() {
    let sink = TestSink::new();
    let logger = logger(&sink, 8);
    log_within_while_held(&logger, Duration::from_millis(50), logger.hold_queue());
}

#[test]
fn log_within_drops_at_its_deadline_while_the_settings_lock_stays_held() {
    let sink = TestSink::new();
    let logger = logger(&sink, 8);
    log_within_while_held(&logger, Duration::from_millis(50), logger.hold_settings());
}

#[test]
fn log_within_with_a_short_deadline_returns_promptly_while_the_queue_lock_is_held() {
    let sink = TestSink::new();
    let logger = logger(&sink, 8);
    log_within_while_held(&logger, Duration::from_millis(5), logger.hold_queue());
}

#[test]
fn log_within_does_not_wait_on_the_queue_mutex_after_it_starts_waiting_for_space() {
    // Regression for `Condvar::wait_timeout`, which re-acquires the mutex without a bound: another
    // thread takes the queue mutex after `log_within` has started waiting on the full queue, and
    // holds it until `log_within` has returned.
    let sink = TestSink::new();
    sink.allow(0);
    let logger = logger(&sink, 2);
    let probes = logger.probes();
    let (done, finished) = mpsc::channel();
    thread::scope(|scope| {
        let _release = stalled_and_full(&sink, &logger, 2);
        let deadline = ahead(Duration::from_millis(300));
        scope.spawn({
            let logger = &logger;
            let done = done.clone();
            move || {
                let admission = logger.log_within(Level::Info, "test", "waiting", deadline);
                done.send((admission, Instant::now()))
                    .expect("the test is listening");
            }
        });
        next_probe(&probes, |probe| probe == Probe::SpacePoll);
        let held = logger.hold_queue();
        let (admission, returned) = finished
            .recv_timeout(BOUND)
            .expect("log_within must return while the queue mutex is held");
        assert_eq!(admission, Admission::Dropped);
        assert!(returned >= deadline);
        assert!(
            returned < deadline + Duration::from_millis(500),
            "{:?} past the deadline",
            returned - deadline
        );
        assert_eq!(held.records.len(), 2, "the holder had the queue throughout");
        drop(held);
    });
    assert_eq!(logger.dropped_total(), 1);
}

#[test]
fn the_non_waiting_admission_code_calls_no_blocking_lock_or_condition_variable_wait() {
    fn region<'a>(source: &'a str, begin: &str, end: &str) -> &'a str {
        let from = source.find(begin).expect("begin marker") + begin.len();
        let to = from + source[from..].find(end).expect("end marker");
        &source[from..to]
    }
    let admission = region(
        SHARED_SOURCE,
        "// BEGIN non-waiting admission",
        "// END non-waiting admission",
    );
    let poll = region(
        LOGGER_SOURCE,
        "fn poll<T>(",
        "/// What formatting a record produced.",
    );
    for (name, code) in [("admission", admission), ("poll", poll)] {
        for forbidden in [
            ".lock()",
            "locked(",
            ".read()",
            ".write()",
            ".wait(",
            ".wait_timeout",
            ".wait_while",
            "current_settings(",
            "read_settings(",
        ] {
            assert!(!code.contains(forbidden), "{name} contains {forbidden}");
        }
    }
    assert!(admission.contains(".try_lock()") && admission.contains(".try_read()"));
    assert!(admission.contains("park_timeout"));
}

#[test]
fn an_expired_deadline_makes_exactly_one_attempt_per_phase() {
    let past = Instant::now()
        .checked_sub(Duration::from_millis(5))
        .expect("the clock has run for more than 5 ms");
    let attempts = |probes: &mpsc::Receiver<Probe>| -> Vec<Probe> { probes.try_iter().collect() };

    // Lock and space free: admitted by that one attempt. The writer is held inside the sink first, so
    // that it cannot be taking the queue lock (as a freshly started writer does) at that moment.
    let sink = TestSink::new();
    sink.allow(0);
    let free = logger(&sink, 4);
    let _release = Release(sink.clone());
    free.log(Level::Info, "test", "held");
    sink.wait_started(1);
    let probes = free.probes();
    assert_eq!(
        free.log_within(Level::Info, "test", "now", past),
        Admission::Queued
    );
    assert_eq!(
        attempts(&probes),
        [Probe::SettingsAttempt, Probe::QueueAttempt]
    );
    sink.allow(usize::MAX);
    assert_eq!(free.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "INFO  test: held\nINFO  test: now\n");

    // Queue lock held: one attempt at the queue, then an immediate drop.
    let held_queue = logger(&TestSink::new(), 4);
    let probes = held_queue.probes();
    let guard = held_queue.hold_queue();
    assert_eq!(
        held_queue.log_within(Level::Info, "test", "x", past),
        Admission::Dropped
    );
    drop(guard);
    assert_eq!(
        attempts(&probes),
        [Probe::SettingsAttempt, Probe::QueueAttempt]
    );
    assert_eq!(held_queue.dropped_total(), 1);

    // Settings lock held: one attempt at the settings, then an immediate drop.
    let held_settings = logger(&TestSink::new(), 4);
    let probes = held_settings.probes();
    let guard = held_settings.hold_settings();
    assert_eq!(
        held_settings.log_within(Level::Info, "test", "x", past),
        Admission::Dropped
    );
    drop(guard);
    assert_eq!(attempts(&probes), [Probe::SettingsAttempt]);
    assert_eq!(held_settings.dropped_total(), 1);

    // Queue full behind a held sink: one look at the space, then an immediate drop.
    let stalled = TestSink::new();
    stalled.allow(0);
    let full = logger(&stalled, 2);
    let _release = stalled_and_full(&stalled, &full, 2);
    let probes = full.probes();
    assert_eq!(
        full.log_within(Level::Info, "test", "x", past),
        Admission::Dropped
    );
    assert_eq!(
        attempts(&probes),
        [
            Probe::SettingsAttempt,
            Probe::QueueAttempt,
            Probe::SpacePoll
        ]
    );
    assert_eq!(full.dropped_total(), 1);
}

#[test]
fn try_log_drops_promptly_and_counts_one_while_a_lock_is_held_or_the_queue_is_full() {
    // Queue lock held.
    let sink = TestSink::new();
    let logger_a = logger(&sink, 8);
    let guard = logger_a.hold_queue();
    let begun = Instant::now();
    assert_eq!(
        logger_a.try_log(Level::Info, "test", "x"),
        Admission::Dropped
    );
    assert!(begun.elapsed() < Duration::from_millis(500));
    drop(guard);
    assert_eq!(logger_a.dropped_total(), 1);

    // Settings lock held.
    let logger_b = logger(&TestSink::new(), 8);
    let guard = logger_b.hold_settings();
    assert_eq!(
        logger_b.try_log(Level::Info, "test", "x"),
        Admission::Dropped
    );
    drop(guard);
    assert_eq!(logger_b.dropped_total(), 1);

    // Queue full behind a held sink.
    let stalled = TestSink::new();
    stalled.allow(0);
    let logger_c = logger(&stalled, 2);
    let _release = stalled_and_full(&stalled, &logger_c, 2);
    let begun = Instant::now();
    assert_eq!(
        logger_c.try_log(Level::Info, "test", "x"),
        Admission::Dropped
    );
    assert!(begun.elapsed() < Duration::from_millis(500));
    assert_eq!(logger_c.dropped_total(), 1);
}

#[test]
fn try_log_reports_filtered_without_a_loss_and_queued_when_it_is_written() {
    let sink = TestSink::new();
    sink.allow(0);
    let mut quiet = settings();
    quiet.filter = Filter::new(Level::Warn);
    let logger = Logger::with_capacity(sink.boxed(), quiet, 8).expect("must be Ok or Some");
    let _release = Release(sink.clone());
    // Hold the writer in the sink first, so that nothing contends with the emitter below.
    logger.log(Level::Error, "test", "held");
    sink.wait_started(1);
    assert_eq!(
        logger.try_log(Level::Debug, "test", "filtered out"),
        Admission::Filtered
    );
    assert_eq!(logger.dropped_total(), 0, "a filtered record is not a loss");
    assert_eq!(
        logger.try_log(Level::Error, "test", "written"),
        Admission::Queued
    );
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "ERROR test: held\nERROR test: written\n");
}

#[test]
fn log_within_reports_filtered_without_a_loss() {
    let sink = TestSink::new();
    let mut quiet = settings();
    quiet.filter = Filter::new(Level::Warn);
    let logger = Logger::new(sink.boxed(), quiet).expect("must be Ok or Some");
    assert_eq!(
        logger.log_within(Level::Debug, "test", "filtered out", ahead(BOUND)),
        Admission::Filtered
    );
    assert_eq!(logger.dropped_total(), 0);
    assert_eq!(
        logger.log_within(Level::Warn, "test", "kept", ahead(BOUND)),
        Admission::Queued
    );
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(sink.output(), "WARN  test: kept\n");
}

#[test]
fn a_closed_queue_drops_at_once_through_every_entry_point() {
    let logger =
        Logger::new(Box::new(FailingSink { write: true }), settings()).expect("must be Ok or Some");
    logger.log(Level::Info, "test", "first");
    wait_until("the writer to give up", || logger.is_closed());
    let begun = Instant::now();
    logger.log(Level::Info, "test", "a");
    assert_eq!(logger.try_log(Level::Info, "test", "b"), Admission::Dropped);
    assert_eq!(
        logger.log_within(Level::Info, "test", "c", ahead(Duration::from_secs(30))),
        Admission::Dropped
    );
    assert!(begun.elapsed() < Duration::from_secs(1));
    // The failed record and the three later ones, each counted once.
    assert_eq!(logger.dropped_total(), 4);
}
