use super::*;

#[test]
fn an_error_needs_no_settings_lock_and_uses_the_retained_format_flags() {
    let sink = TestSink::new();
    let logger = Arc::new(logger(&sink, 8));
    let mut coloured = settings();
    coloured.colour = true;
    logger.set_settings(coloured);
    let held = logger.hold_settings();
    // The calls run on a bounded worker while this thread keeps the settings guard. If an error call
    // waited for the lock, the bound would fail the test here, and unwinding would drop the guard.
    let worker = Arc::clone(&logger);
    let (admissions, took) = bounded(
        "the error calls while the settings lock is held",
        move || {
            let begun = Instant::now();
            let errors = [
                ("future", ahead(Duration::from_secs(30))),
                ("expired", expired()),
            ]
            .map(|(text, deadline)| error(&worker, text, deadline));
            let took = begun.elapsed();
            // The same calls at info still need the filter, so they still drop.
            let infos = [expired(), ahead(Duration::from_millis(20))]
                .map(|deadline| worker.log_within(Level::Info, "test", "x", deadline));
            ((errors, infos), took)
        },
    );
    assert_eq!(admissions.0, [Admission::Queued; 2]);
    assert_eq!(admissions.1, [Admission::Dropped; 2]);
    assert!(
        took < Duration::from_millis(500),
        "an error must not wait for the settings lock: {took:?}"
    );
    drop(held);
    assert!(matches!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            dropped: 2,
            queued: 0,
            ..
        }
    ));
    let written = lines(&sink);
    assert_eq!(
        written[..2],
        [
            "\x1b[31mERROR\x1b[0m test: future",
            "\x1b[31mERROR\x1b[0m test: expired",
        ]
    );
    // The drops are reported in one or two warnings, coloured by the flags in force.
    let reported: u32 = written[2..]
        .iter()
        .map(|line| {
            let count = line
                .strip_prefix("\x1b[33mWARN\x1b[0m  log: ")
                .and_then(|rest| rest.strip_suffix(" record(s) dropped"))
                .expect("a coloured drop report");
            count.parse::<u32>().expect("a count")
        })
        .sum();
    assert_eq!(reported, 2);
}

#[test]
fn an_error_survives_a_full_queue_and_a_held_queue_lock_where_progress_is_dropped() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, 2));
    let _release = stalled_and_full(&sink, &logger, 2);
    // Full queue: the error waits out its short deadline, then goes to the reserve.
    assert_eq!(
        error(&logger, "full", ahead(Duration::from_millis(30))),
        Admission::Queued
    );
    assert_eq!(logger.reserved(), 1);
    assert_eq!(
        logger.log_within(
            Level::Info,
            "test",
            "lost",
            ahead(Duration::from_millis(30))
        ),
        Admission::Dropped
    );
    // Held queue lock (with the queue also full): the same.
    assert_eq!(reserve_error(&logger, "locked"), Admission::Queued);
    assert_eq!(logger.reserved(), 2);
    assert_eq!(logger.dropped_total(), 1);
    sink.allow(usize::MAX);
    assert!(matches!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            dropped: 1,
            queued: 0,
            ..
        }
    ));
    let written = lines(&sink);
    assert!(
        written.contains(&"ERROR test: full".to_owned()),
        "{written:?}"
    );
    assert!(
        written.contains(&"ERROR test: locked".to_owned()),
        "{written:?}"
    );
    assert!(!written.contains(&"INFO  test: lost".to_owned()));
}

#[test]
fn a_reserved_error_goes_out_before_the_next_batch_but_after_a_batch_already_taken() {
    // E, A, B: A and B are still queued when the error is reserved.
    let (sink, logger, _release) = stalled_in_r0(8);
    logger.log(Level::Info, "test", "A");
    logger.log(Level::Info, "test", "B");
    assert_eq!(reserve_error(&logger, "E"), Admission::Queued);
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(
        lines(&sink),
        [
            "INFO  test: r0",
            "ERROR test: E",
            "INFO  test: A",
            "INFO  test: B"
        ]
    );

    // A, B, E: the batch [A, B] was already taken when the error is reserved.
    let (sink, logger, _release) = stalled_in_r0(8);
    logger.log(Level::Info, "test", "A");
    logger.log(Level::Info, "test", "B");
    sink.allow(1);
    sink.wait_started(2);
    assert_eq!(reserve_error(&logger, "E"), Admission::Queued);
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(
        lines(&sink),
        [
            "INFO  test: r0",
            "INFO  test: A",
            "INFO  test: B",
            "ERROR test: E"
        ]
    );

    // A, E, B: A was taken (alone) and B still queued.
    let (sink, logger, _release) = stalled_in_r0(8);
    logger.log(Level::Info, "test", "A");
    sink.allow(1);
    sink.wait_started(2);
    logger.log(Level::Info, "test", "B");
    assert_eq!(reserve_error(&logger, "E"), Admission::Queued);
    sink.allow(usize::MAX);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(
        lines(&sink),
        [
            "INFO  test: r0",
            "INFO  test: A",
            "ERROR test: E",
            "INFO  test: B"
        ]
    );
}

#[test]
fn when_a_pass_starts_with_both_a_reserved_error_and_a_batch_waiting_the_error_goes_first() {
    // The writer is held inside the sink flush that follows r0, so A, B and the reserved E are all
    // waiting when its next pass starts.
    let sink = TestSink::new();
    sink.set_flush_mode(FlushMode::Hold);
    let _release = Release(sink.clone());
    let logger = Arc::new(logger(&sink, 8));
    logger.log(Level::Info, "test", "r0");
    wait_until("the writer to be held in its flush", || sink.flushes() == 1);
    logger.log(Level::Info, "test", "A");
    logger.log(Level::Info, "test", "B");
    assert_eq!(reserve_error(&logger, "E"), Admission::Queued);
    sink.set_flush_mode(FlushMode::Succeed);
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    assert_eq!(
        lines(&sink),
        [
            "INFO  test: r0",
            "ERROR test: E",
            "INFO  test: A",
            "INFO  test: B"
        ]
    );
}

#[test]
fn several_error_producers_publishing_while_the_writer_drains_lose_nothing() {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, 1));
    let _release = Release(sink.clone());
    logger.log(Level::Info, "test", "r0");
    sink.wait_started(1);
    logger.log(Level::Info, "test", "fill");
    let producers: Vec<_> = (0..8)
        .map(|producer| {
            let logger = Arc::clone(&logger);
            let sink = sink.clone();
            thread::spawn(move || {
                let mut queued = 0_u32;
                for number in 0..100 {
                    if error(&logger, &format!("p{producer}-{number}"), expired())
                        == Admission::Queued
                    {
                        queued += 1;
                    }
                    if producer == 0 && number == 50 {
                        // The writer starts draining while the others are still publishing.
                        sink.allow(usize::MAX);
                    }
                }
                queued
            })
        })
        .collect();
    let queued: u32 = producers
        .into_iter()
        .map(|producer| producer.join().expect("the producer ends"))
        .sum();
    assert_eq!(queued, 800, "no slot is ever short: 800 < {RESERVE_SLOTS}");
    assert_eq!(logger.flush(BOUND), FlushOutcome::Complete);
    let written = lines(&sink);
    let errors: HashSet<_> = written
        .iter()
        .filter(|line| line.starts_with("ERROR test: p"))
        .collect();
    assert_eq!(
        written
            .iter()
            .filter(|line| line.starts_with("ERROR"))
            .count(),
        800,
        "every error is written once"
    );
    assert_eq!(errors.len(), 800, "and none twice");
    assert_eq!(logger.dropped_total(), 0);
}

/// Pauses the reserve producer at `point` on its first arrival. Returns the channel that says it has
/// arrived and the one that releases it.
fn pause_producer(logger: &Logger, point: ReservePoint) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (arrived_tx, arrived) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let arrived_tx = Mutex::new(arrived_tx);
    let release_rx = Mutex::new(release_rx);
    logger.set_pause(move |at| {
        if at == point {
            let _ = arrived_tx.lock().expect("must be Ok or Some").send(());
            let _ = release_rx
                .lock()
                .expect("must be Ok or Some")
                .recv_timeout(SINK_PATIENCE);
        }
    });
    (arrived, release)
}

/// A closure forced before or after a publication, with a record in the sink and the writer failing.
fn closing_around_a_publication(point: ReservePoint) -> (Admission, u64, String) {
    let sink = TestSink::new();
    sink.allow(0);
    let logger = Arc::new(logger(&sink, 4));
    let _release = Release(sink.clone());
    logger.log(Level::Info, "test", "x");
    sink.wait_started(1);
    let (arrived, release) = pause_producer(&logger, point);
    let held = logger.hold_queue();
    let producer = {
        let logger = Arc::clone(&logger);
        thread::spawn(move || error(&logger, "raced", expired()))
    };
    arrived
        .recv_timeout(BOUND)
        .expect("the producer reaches the pause");
    // The writer fails now. It closes the reserve and then waits for the paused publication.
    sink.fail_writes();
    wait_until("the reserve to close", || logger.reserve_closed());
    assert!(
        !producer.is_finished(),
        "the producer is still paused; the writer waits for it, not the other way round"
    );
    release.send(()).expect("the producer is waiting");
    drop(held);
    let admission = producer.join().expect("the producer ends");
    wait_until("the writer to finish", || logger.is_closed());
    let outcome = logger.flush(BOUND);
    let FlushOutcome::Incomplete {
        queued, in_flight, ..
    } = outcome
    else {
        panic!("a failed sink cannot flush completely: {outcome:?}");
    };
    assert_eq!((queued, in_flight), (0, false));
    (admission, logger.dropped_total(), sink.output())
}

#[test]
fn a_closure_just_before_a_publication_drops_the_record_once() {
    let (admission, dropped, output) = closing_around_a_publication(ReservePoint::Marked);
    assert_eq!(admission, Admission::Dropped);
    assert_eq!(
        dropped, 2,
        "the failed record `x` and the refused error, each once"
    );
    assert!(output.is_empty());
}

#[test]
fn a_closure_between_the_closed_check_and_the_store_waits_for_the_publication() {
    // The producer has seen the reserve open; the writer then closes it. The writer must wait for
    // the publication, so the record that is then stored is drained and counted, not stranded.
    let (admission, dropped, output) = closing_around_a_publication(ReservePoint::Checked);
    assert_eq!(admission, Admission::Queued);
    assert_eq!(
        dropped, 2,
        "`x` and the stored error, each counted exactly once"
    );
    assert!(output.is_empty());
}

#[test]
fn a_closure_just_after_a_publication_counts_the_stored_record_once() {
    let (admission, dropped, output) = closing_around_a_publication(ReservePoint::Stored);
    assert_eq!(
        admission,
        Admission::Queued,
        "it was stored before the closure"
    );
    assert_eq!(
        dropped, 2,
        "`x` and the stranded error, each once, none both written and counted"
    );
    assert!(output.is_empty());
}

#[test]
fn a_sink_panic_with_reserved_records_pending_counts_each_exactly_once() {
    let (sink, logger, _release) = stalled_in_r0(2);
    logger.log(Level::Info, "test", "q1");
    logger.log(Level::Info, "test", "q2");
    for number in 0..5 {
        assert_eq!(
            reserve_error(&logger, &format!("e{number}")),
            Admission::Queued
        );
    }
    assert_eq!(logger.reserved(), 5);
    sink.panic_writes();
    assert_eq!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            queued: 0,
            in_flight: false,
            dropped: 8,
            sink_error: Some(io::ErrorKind::Other),
        }
    );
    assert_eq!(
        logger.dropped_total(),
        8,
        "r0 in the sink, two queued and five reserved"
    );
    assert_eq!(logger.reserved(), 0);
    assert!(sink.output().is_empty());
    assert!(
        !logger.await_errors(Duration::from_secs(30)),
        "closed with errors undelivered"
    );
}

#[test]
fn the_1025th_pending_error_is_dropped_and_counted() {
    let (sink, logger, _release) = stalled_in_r0(1);
    logger.log(Level::Info, "test", "fill");
    for number in 0..RESERVE_SLOTS {
        assert_eq!(
            error(&logger, &format!("e{number}"), expired()),
            Admission::Queued,
            "error {number}"
        );
    }
    assert_eq!(logger.reserved(), RESERVE_SLOTS);
    assert_eq!(
        error(&logger, "one too many", expired()),
        Admission::Dropped
    );
    assert_eq!(logger.dropped_total(), 1);
    assert_eq!(logger.reserved(), RESERVE_SLOTS);
    sink.allow(usize::MAX);
    assert!(matches!(
        logger.flush(BOUND),
        FlushOutcome::Incomplete {
            dropped: 1,
            queued: 0,
            ..
        }
    ));
    assert_eq!(
        sink.output().matches("ERROR test: e").count(),
        RESERVE_SLOTS,
        "the 1024 reserved errors are all written"
    );
}

#[test]
fn reserve_publication_skips_a_contended_slot_and_never_waits_when_every_slot_is_held() {
    let (_sink, logger, _release) = stalled_in_r0(1);
    logger.log(Level::Info, "test", "fill");
    // One held slot: the producer moves to the next and is queued.
    {
        let one = logger.hold_slots(0..1);
        let again = Arc::clone(&logger);
        let admission = bounded("a publication beside a held slot", move || {
            error(&again, "beside", expired())
        });
        assert_eq!(admission, Admission::Queued);
        drop(one);
    }
    // Every slot held: it must come back at once, and drop and count.
    let all = logger.hold_slots(0..RESERVE_SLOTS);
    let again = Arc::clone(&logger);
    let begun = Instant::now();
    let admission = bounded("a publication with every slot held", move || {
        error(&again, "nowhere", expired())
    });
    assert_eq!(admission, Admission::Dropped);
    assert!(begun.elapsed() < Duration::from_secs(1));
    drop(all);
    assert_eq!(logger.dropped_total(), 1);
}

#[test]
fn the_reserve_publication_code_calls_no_blocking_lock_or_condition_variable_wait() {
    let source = LOGGER_SOURCE;
    let begin = "// BEGIN non-waiting reserve publication";
    let from = source.find(begin).expect("begin marker") + begin.len();
    let to = from
        + source[from..]
            .find("// END non-waiting reserve publication")
            .expect("end marker");
    let code = &source[from..to];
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
        "self.queue.",
    ] {
        assert!(
            !code.contains(forbidden),
            "reserve publication contains {forbidden}"
        );
    }
    assert!(code.contains(".try_lock()"));
}
