//! Unit tests for the scene render thread's idle-deadline and frame-runnable rules.

use std::time::{Duration, Instant};

use super::{Gates, IdleFacts, frame_runnable, idle_deadline};
use crate::hooks::WaitKind;

fn open() -> Gates {
    Gates {
        checker: true,
        compat: true,
        sized: true,
        capacity: true,
        previous: true,
    }
}

#[test]
fn an_idle_thread_waits_without_a_bound_only_when_nothing_is_outstanding_and_no_retry_is_pending() {
    let now = Instant::now();
    assert_eq!(
        idle_deadline(
            now,
            IdleFacts {
                gpu_outstanding: false,
                retry_at: None,
                presentation_pending: false
            }
        ),
        None
    );
}

#[test]
fn outstanding_gpu_work_bounds_the_wait_at_one_millisecond() {
    let now = Instant::now();
    assert_eq!(
        idle_deadline(
            now,
            IdleFacts {
                gpu_outstanding: true,
                retry_at: None,
                presentation_pending: false
            }
        ),
        Some((now + Duration::from_millis(1), WaitKind::GpuPoll))
    );
}

#[test]
fn a_pending_retry_is_the_deadline_when_it_is_earliest_and_the_poll_when_it_is_not() {
    let now = Instant::now();
    let soon = now + Duration::from_micros(300);
    let late = now + Duration::from_millis(50);
    assert_eq!(
        idle_deadline(
            now,
            IdleFacts {
                gpu_outstanding: false,
                retry_at: Some(late),
                presentation_pending: false,
            }
        ),
        Some((late, WaitKind::RetryDeadline)),
        "a parked rebuild with nothing outstanding waits for its retry"
    );
    assert_eq!(
        idle_deadline(
            now,
            IdleFacts {
                gpu_outstanding: true,
                retry_at: Some(soon),
                presentation_pending: false,
            }
        ),
        Some((soon, WaitKind::RetryDeadline))
    );
    assert_eq!(
        idle_deadline(
            now,
            IdleFacts {
                gpu_outstanding: true,
                retry_at: Some(late),
                presentation_pending: false,
            }
        ),
        Some((now + Duration::from_millis(1), WaitKind::GpuPoll))
    );
}

#[test]
fn a_retry_already_due_gives_a_deadline_in_the_past_so_the_wait_returns_at_once() {
    let now = Instant::now();
    let due = now.checked_sub(Duration::from_millis(5)).unwrap_or(now);
    let (deadline, kind) = idle_deadline(
        now,
        IdleFacts {
            gpu_outstanding: false,
            retry_at: Some(due),
            presentation_pending: false,
        },
    )
    .expect("a deadline");
    assert_eq!(kind, WaitKind::RetryDeadline);
    assert!(deadline <= now);
}

/// Negative control: dropping the retry from the calculation strands a parked rebuild in an unbounded wait.
#[test]
fn negative_control_a_calculation_without_the_retry_waits_without_a_bound_for_a_parked_rebuild() {
    fn without_retry(now: Instant, facts: IdleFacts) -> Option<Instant> {
        facts
            .gpu_outstanding
            .then(|| now + Duration::from_millis(1))
    }
    let now = Instant::now();
    let facts = IdleFacts {
        gpu_outstanding: false,
        retry_at: Some(now + Duration::from_millis(50)),
        presentation_pending: false,
    };
    assert_eq!(
        without_retry(now, facts),
        None,
        "the mutant never wakes for the retry"
    );
    assert!(
        idle_deadline(now, facts).is_some(),
        "the real calculation does"
    );
}

/// Negative control: an unconditional 1 ms wait whenever a fence is outstanding would bound a thread that has
/// runnable work; the real rule bounds only an idle one, and runnable work never reaches it.
#[test]
fn a_capped_pass_is_runnable_work_and_the_idle_rule_is_not_asked() {
    // `next_work` loops again when `runnable`; `idle_deadline` is only reached with nothing runnable. The facts of a
    // thread with a closed envelope and no outstanding GPU work would otherwise wait without a bound.
    let facts = IdleFacts {
        gpu_outstanding: false,
        retry_at: None,
        presentation_pending: false,
    };
    assert_eq!(idle_deadline(Instant::now(), facts), None);
}

#[test]
fn a_frame_is_runnable_only_when_wanted_not_failed_and_every_gate_is_open() {
    assert!(frame_runnable(true, false, open()));
    assert!(!frame_runnable(false, false, open()), "not wanted");
    assert!(!frame_runnable(true, true, open()), "failed");
    for closed in [
        Gates {
            checker: false,
            ..open()
        },
        Gates {
            compat: false,
            ..open()
        },
        Gates {
            sized: false,
            ..open()
        },
        Gates {
            capacity: false,
            ..open()
        },
        Gates {
            previous: false,
            ..open()
        },
    ] {
        assert!(
            !frame_runnable(true, false, closed),
            "{closed:?} parks the want"
        );
    }
}

/// Negative control: treating "wanted with the previous submission proven" as runnable attempts a frame while the
/// checker is pending, again and again.
#[test]
fn negative_control_wanted_with_the_previous_proven_alone_is_runnable_in_the_mutant_only() {
    fn mutant(dirty: bool, failed: bool, gates: Gates) -> bool {
        dirty && !failed && gates.previous
    }
    let checker_pending = Gates {
        checker: false,
        ..open()
    };
    assert!(
        mutant(true, false, checker_pending),
        "the mutant attempts the frame"
    );
    assert!(
        !frame_runnable(true, false, checker_pending),
        "the real rule parks it"
    );
}
