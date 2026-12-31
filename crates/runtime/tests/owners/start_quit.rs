//! The start phase of `ck-runtime` with polls and a quit request: slicing without cancelling, one real
//! deadline, a quit during start-up, and the fixed order when a quit coincides with something else.
//!
//! The fakes keep the cooperative contract: a poll that has nothing to report waits its whole budget,
//! so a deadline is reached by waiting, never by sleeping past a budget. The overlaps are made by fake
//! scripts (a poll that sets the flag as it returns), not by racing threads.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ck_runtime::{Failure, Outcome, Report, RunEnd, Runtime, ServiceError};

use super::fakes::{Cleanup, Fakes, NeverCompletes, QuitAt, Script, Step};
use super::harness::Output;
use super::scenario;

const QUIT_RECORD: &str = "INFO  runtime: quit requested during start-up";

fn flag() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

/// Adds a run closure that notes `run` in the call log, to show that it was (not) called.
fn with_marked_run(runtime: Runtime, fakes: &Arc<Fakes>) -> Runtime {
    let fakes = Arc::clone(fakes);
    runtime.with_run(move |_| {
        fakes.mark("run");
        RunEnd::Finished
    })
}

fn started_failed(service: &str, message: &str) -> Outcome {
    Outcome::StartFailed {
        service: service.to_owned(),
        error: ServiceError::new(message),
        stop_failures: Vec::new(),
    }
}

/// A report whose outcome is `Clean` with the quit flag seen.
fn clean_quit(unfinished: &[&str]) -> Report {
    Report {
        outcome: Outcome::Clean,
        missed: Vec::new(),
        unfinished: unfinished.iter().map(|name| (*name).to_owned()).collect(),
        quit: true,
    }
}

fn has(calls: &[String], what: &str) -> bool {
    calls.iter().any(|call| call == what)
}

/// Drives `runtime`, with a run closure that marks `run`, and returns the report, the records and the
/// call log.
fn drive_marked(
    output: &Output,
    fakes: &Arc<Fakes>,
    runtime: Runtime,
) -> (Report, Vec<String>, Vec<String>) {
    let (report, records) = output.drive(with_marked_run(runtime, fakes));
    (report, records, fakes.calls())
}

#[path = "start_quit/deadlines.rs"]
mod deadlines;
#[path = "start_quit/quit_during_start.rs"]
mod quit_during_start;
#[path = "start_quit/quit_precedence.rs"]
mod quit_precedence;
