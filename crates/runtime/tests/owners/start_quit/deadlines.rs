//! Sliced-poll owner readiness and start deadline tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// Slicing and the one real deadline
// ---------------------------------------------------------------------------------------------

#[test]
fn slicing_does_not_cancel_a_slow_owner_and_the_records_are_today_s() {
    let (_serial, output) = scenario();
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let slow = Script {
        pending_ready_polls: 20,
        pending_started_polls: 20,
        ..Script::default()
    };
    let begun = Instant::now();
    let (report, records) = output.drive(
        Runtime::new(vec![fakes.service("svc")])
            .with_owners(vec![fakes.spawn("a", slow)])
            .with_poll_slice(Duration::from_millis(10)),
    );
    assert!(
        begun.elapsed() >= Duration::from_millis(350),
        "20 pending polls of 10 ms each, twice: {:?}",
        begun.elapsed()
    );
    assert_eq!(
        report,
        Report {
            outcome: Outcome::Clean,
            missed: Vec::new(),
            unfinished: Vec::new(),
            quit: false,
        }
    );
    assert_eq!(
        records,
        [
            "INFO  runtime: started svc",
            "INFO  runtime: started a",
            "INFO  runtime: start-up complete",
            "INFO  runtime: stopped a",
            "INFO  runtime: stopped svc",
            "INFO  runtime: shutdown complete",
        ]
    );
    let (ready_polls, started_polls) = fakes.polls_of("a");
    assert!(
        ready_polls >= 21 && started_polls >= 21,
        "slicing really happened: {ready_polls} and {started_polls} polls"
    );
    assert!(
        !has(&fakes.calls(), "cancel a"),
        "no cancel: {:?}",
        fakes.calls()
    );
    assert!(
        fakes.waits().is_empty(),
        "no abandoning wait was made: {:?}",
        fakes.waits()
    );
}

#[test]
fn an_owner_that_never_becomes_ready_gets_exactly_one_zero_budget_wait_at_the_deadline() {
    let (_serial, output) = scenario();
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let start = Duration::from_millis(300);
    let cleanup = Duration::from_secs(1);
    let begun = Instant::now();
    let (report, records) = output.drive(
        Runtime::new(Vec::new())
            .with_owners(vec![fakes.spawn(
                "a",
                Script {
                    ready: Step::Stuck,
                    ends_on_cancel: true,
                    ..Script::default()
                },
            )])
            .with_owner_deadlines(start, Duration::from_secs(5), cleanup),
    );
    let elapsed = begun.elapsed();
    assert_eq!(
        report.outcome,
        started_failed("a", "missed its start deadline")
    );
    assert_eq!(report.missed, ["a"]);
    assert!(!report.quit);
    assert_eq!(fakes.waits(), ["wait_ready a zero_budget=true"]);
    assert_eq!(
        records,
        [
            "ERROR runtime: a missed its start deadline",
            "INFO  runtime: shutdown complete"
        ]
    );
    assert!(has(&fakes.calls(), "cancel a"), "{:?}", fakes.calls());
    assert!(
        elapsed >= start && elapsed < start + cleanup + Duration::from_millis(700),
        "{elapsed:?}"
    );
    assert!(fakes.polls_of("a").0 >= 10, "the wait was sliced");
}

#[test]
fn a_start_that_never_completes_gets_exactly_one_zero_budget_wait_at_the_deadline() {
    let (_serial, output) = scenario();
    let fakes = Fakes::new();
    let _cleanup = Cleanup(Arc::clone(&fakes));
    let start = Duration::from_millis(300);
    let cleanup = Duration::from_secs(1);
    let begun = Instant::now();
    let (report, records) = output.drive(
        Runtime::new(Vec::new())
            .with_owners(vec![fakes.spawn(
                "a",
                Script {
                    start: Step::Stuck,
                    ends_on_cancel: true,
                    ..Script::default()
                },
            )])
            .with_owner_deadlines(start, Duration::from_secs(5), cleanup),
    );
    let elapsed = begun.elapsed();
    assert_eq!(
        report.outcome,
        started_failed("a", "missed its start deadline")
    );
    assert_eq!(report.missed, ["a"]);
    assert_eq!(fakes.waits(), ["await_started a zero_budget=true"]);
    assert_eq!(
        records,
        [
            "ERROR runtime: a missed its start deadline",
            "INFO  runtime: shutdown complete"
        ]
    );
    assert!(has(&fakes.calls(), "cancel a"));
    assert!(
        elapsed >= start && elapsed < start + cleanup + Duration::from_millis(700),
        "{elapsed:?}"
    );
}

#[test]
fn a_result_that_arrives_at_the_last_moment_is_used_normally_not_counted_as_missed() {
    // The polls never report the result, but it is there when the zero-budget observation is made at
    // the deadline: for readiness, for the start, or for both (the start reply is put in at once, so no
    // worker has to be scheduled in between).
    let (_serial, output) = scenario();
    let cases: [(NeverCompletes, &[&str]); 3] = [
        (NeverCompletes::Ready, &["wait_ready a zero_budget=true"]),
        (
            NeverCompletes::Started,
            &["await_started a zero_budget=true"],
        ),
        (
            NeverCompletes::Both,
            &[
                "wait_ready a zero_budget=true",
                "await_started a zero_budget=true",
            ],
        ),
    ];
    for (never, waits) in cases {
        let fakes = Fakes::new();
        let _cleanup = Cleanup(Arc::clone(&fakes));
        let (report, records) = output.drive(
            Runtime::new(Vec::new())
                .with_owners(vec![fakes.spawn(
                    "a",
                    Script {
                        polls_never_complete: never,
                        instant_start: true,
                        ..Script::default()
                    },
                )])
                .with_owner_deadlines(
                    Duration::from_millis(150),
                    Duration::from_secs(5),
                    Duration::from_secs(1),
                ),
        );
        assert_eq!(
            report,
            Report {
                outcome: Outcome::Clean,
                missed: Vec::new(),
                unfinished: Vec::new(),
                quit: false,
            }
        );
        assert_eq!(fakes.waits(), waits);
        assert_eq!(
            records,
            [
                "INFO  runtime: started a",
                "INFO  runtime: start-up complete",
                "INFO  runtime: stopped a",
                "INFO  runtime: shutdown complete",
            ]
        );
        assert!(!has(&fakes.calls(), "cancel a"));
    }
}
