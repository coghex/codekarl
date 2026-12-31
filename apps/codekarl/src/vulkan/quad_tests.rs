//! The quad on the `glfw-vulkan` path, over the fake stack and without a window or a GPU: what a script's
//! `render.quad` becomes at the quad side, the sink check, the refusal and its priority, the format notice and its
//! final drain, the first-frame record and the end paths. The same `Run`, backend and adapter the production run
//! uses run over [`FakeStack`]; the notice and first-frame records are read from a process logger installed for
//! these tests (see [`super::logging`]).

use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ck_render_2d::{Gpu2d, QuadSink, Renderer};
use ck_runtime::RunEnd;
use ck_window::{Backend, CleanupResult, Presenter, PresenterReport};

use super::fake::{FakeStack, Scene, Script};
use super::logging::{
    CAPACITY, await_parked, close_sink, counts, hold_sink_and_fill_the_queue, park_the_writer,
    scenario,
};
use super::tests::{at, desc, events, parts, run_over, start_on};
use super::{BindingNote, TOLERATED_MARKER};
use super::{VulkanAdapter, VulkanBackend};
use crate::boundary::supervisor::Supervised;
use crate::fakes::{End, PresenterScript};
use crate::lifecycle::ResourceLatch;
use crate::testing::{Extras, Harness, WINDOW};
use crate::windowed::render_tests::{Recording, SCRIPT, Shape, assets, snapshots_of};
use crate::windowed::{self, DRAIN};

/// The output rule `vulkan_app.rs` applies to a real window's output, here over the records these runs wrote.
#[path = "../../tests/validation_rule/mod.rs"]
mod validation_rule;

/// What a run over the fake stack left behind.
struct Outcome {
    end: RunEnd,
    scenes: Vec<Scene>,
    log: Vec<String>,
    harness: Harness,
}

/// Runs `body` (after `window.open`) through `run_window_keeping` with the production backend and adapter over a
/// fake stack with `script`, with an assets directory holding `small.png` (8 x 4).
fn run_script(script: Script, body: &str) -> Outcome {
    let dir = assets();
    let harness = Harness::new(
        &format!("{WINDOW}\n{body}"),
        Extras {
            assets: Some(dir.0.clone()),
            ..Extras::default()
        },
    );
    let (log, recorded) = super::tests::vector_log();
    let stack = FakeStack::new(script, log, Arc::clone(&harness.notifier));
    let slot = Arc::clone(&stack.slot);
    let notifier = Arc::clone(&harness.notifier);
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || notifier.wake());
    let run = super::fake::new_run(stack, Arc::clone(&wake));
    let presenter = Renderer::new(
        VulkanAdapter::new(Rc::clone(&run), wake),
        Arc::clone(&harness.bridge),
    );
    let (opener, kept) = (Rc::clone(&run), Rc::clone(&run));
    let latch = ResourceLatch::new();
    let end = windowed::run_window_keeping(
        &harness.env(),
        move || VulkanBackend::open(opener),
        presenter,
        &latch,
        DRAIN,
        &|| kept.retained().is_some(),
    );
    let scenes = slot
        .scenes
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    drop(dir);
    Outcome {
        end,
        scenes,
        log: events(&recorded),
        harness,
    }
}

const OPEN_AND_CLOSE: &str = "window.on_opened(function() window.close() end)";

const NOTICE: &str =
    "textured quad skipped: the glfw-vulkan surface format is R16G16B16A16_SFLOAT, not UNORM";

/// How many records end with `text`.
fn count(records: &[String], text: &str) -> usize {
    records
        .iter()
        .filter(|record| record.ends_with(text))
        .count()
}

/// A started adapter over a fake stack with `script`, its log, and the pieces it needs to stay alive.
struct Started {
    adapter: VulkanAdapter<FakeStack>,
    _backend: VulkanBackend<FakeStack>,
    log: Arc<Mutex<Vec<String>>>,
}

fn started(script: Script) -> Started {
    let (run, log) = run_over(script);
    let (backend, mut adapter) = parts(&run);
    let mut backend = backend.expect("opened");
    let created = backend.create_window(&desc()).expect("a window");
    start_on(&mut adapter, &created).expect("started");
    Started {
        adapter,
        _backend: backend,
        log,
    }
}

fn with_notice() -> Script {
    Script {
        notice: Some("R16G16B16A16_SFLOAT".to_owned()),
        ..Script::default()
    }
}

/// The adapter stopped and polled to its end, as the loop does.
fn end_of(run: &mut Started, within: Duration) -> Option<CleanupResult> {
    run.adapter.request_stop();
    run.adapter.poll_end(within)
}

// The two end-of-run notice tests assert an exact count of one record. A refused record is dropped without waiting (design §7.3), and
// this process's one logger is shared with every test that runs a window (their records fill its queue, and their writes contend for
// its lock), so each of those tests runs in a process of its own, where the logger it installs has no other writer. Even there the
// logger's own writer thread looks at the queue under its lock whenever it wakes, which can refuse the one non-waiting attempt, so the
// case parks that thread first: it is seen blocked inside the held sink, holds no lock of the queue, and the empty queue has room
// for the notice (CK-444).

/// The case the child runs; absent in the parent and in an ordinary `cargo test`.
const ISOLATED_CASE: &str = "CK_QUAD_ISOLATED_CASE";
/// The longest a child may run.
const ISOLATED_DEADLINE: Duration = Duration::from_secs(60);

fn binding(fallback: bool, text: &str) -> Script {
    Script {
        binding: Some(BindingNote {
            fallback,
            text: text.to_owned(),
        }),
        ..Script::default()
    }
}

/// The records that contain `text`.
fn containing<'a>(records: &'a [String], text: &str) -> Vec<&'a String> {
    records
        .iter()
        .filter(|record| record.contains(text))
        .collect()
}

/// Several calls of the adapter, as the loop makes them.
fn some_passes(run: &mut Started) {
    for _ in 0..3 {
        let _ = run.adapter.take_report();
        run.adapter.set_clear([0.2, 0.2, 0.2]);
        run.adapter.request_redraw();
    }
}

const TOLERATED_ENTRY: &str =
    "[ERROR VALIDATION] VUID-vkCreateDescriptorSetLayout-support-09582: layout unsupported";
const OTHER_ENTRY: &str = "[ERROR VALIDATION] VUID-vkCmdDraw-None-02699: something else";
const LATE_ENTRY: &str =
    "[ERROR VALIDATION] VUID-vkDestroyInstance-instance-00629: from the destruction";

/// The child's entry: a no-op in an ordinary test run, the whole case when the parent asks for one.
#[test]
fn isolated_notice_child() {
    let Some(case) = std::env::var_os(ISOLATED_CASE) else {
        return;
    };
    match case.to_string_lossy().as_ref() {
        "proven" => notices_and_first_frame::notice_at_end(true),
        "unproven" => notices_and_first_frame::notice_at_end(false),
        "full" => notices_and_first_frame::notice_given_up_when_the_logger_is_full(),
        "traffic" => notices_and_first_frame::the_writer_parked_on_traffic_before_the_marker(),
        "clean" => notices_and_first_frame::the_writer_parks_on_one_admitted_marker_with_nothing_dropped(),
        "ordinary" => notices_and_first_frame::full_is_an_ordinary_record_refused_after_waiting(),
        "a_saturated_logger_in_this_process_does_not_reach_the_notice_cases_case" => notices_and_first_frame::a_saturated_logger_in_this_process_does_not_reach_the_notice_cases_case(),
        "a_saturated_logger_refuses_the_record_which_is_retried_while_the_run_is_active_case" => notices_and_first_frame::a_saturated_logger_refuses_the_record_which_is_retried_while_the_run_is_active_case(),
        "a_saturated_logger_makes_an_end_path_give_the_record_up_without_waiting_case" => notices_and_first_frame::a_saturated_logger_makes_an_end_path_give_the_record_up_without_waiting_case(),
        "a_stalled_logger_costs_the_end_drain_one_bounded_wait_not_one_per_record_case" => binding_and_drain::a_stalled_logger_costs_the_end_drain_one_bounded_wait_not_one_per_record_case(),
        "the_end_drain_waits_no_longer_than_the_callers_remaining_budget_case" => binding_and_drain::the_end_drain_waits_no_longer_than_the_callers_remaining_budget_case(),
        "a_refused_destruction_retains_without_a_second_wait_beyond_the_callers_budget_case" => binding_and_drain::a_refused_destruction_retains_without_a_second_wait_beyond_the_callers_budget_case(),
        "the_loops_teardown_shares_one_deadline_between_the_destruction_drain_and_the_retention_case" => binding_and_drain::the_loops_teardown_shares_one_deadline_between_the_destruction_drain_and_the_retention_case(),
        "a_render_record_outlasts_a_moments_contention_where_try_log_drops_and_counts_it_case" => logging_bounds::a_render_record_outlasts_a_moments_contention_where_try_log_drops_and_counts_it_case(),
        "a_render_record_still_drops_and_counts_when_the_logger_stays_held_past_its_bound_case" => logging_bounds::a_render_record_still_drops_and_counts_when_the_logger_stays_held_past_its_bound_case(),
        "an_end_paths_announcement_takes_no_wait_even_when_the_logger_is_saturated_case" => logging_bounds::an_end_paths_announcement_takes_no_wait_even_when_the_logger_is_saturated_case(),
        "a_late_report_after_the_stop_request_takes_no_wait_even_when_the_logger_is_saturated_case" => logging_bounds::a_late_report_after_the_stop_request_takes_no_wait_even_when_the_logger_is_saturated_case(),
        other => panic!("no such notice case: {other}"),
    }
}

/// Runs the notice case `case` in a fresh child of this executable, under the supervisor, and requires that it ran
/// (a filter that selects no test also exits 0) and passed.
fn in_a_process_of_its_own(case: &str) {
    let mut command = Command::new(std::env::current_exe().expect("this executable"));
    command
        .args([
            "--exact",
            "vulkan::quad_tests::isolated_notice_child",
            "--test-threads=1",
        ])
        .env(ISOLATED_CASE, case);
    let seen = Supervised::spawn(command, ISOLATED_DEADLINE)
        .and_then(Supervised::finish)
        .unwrap_or_else(|error| panic!("{case}: {error}"));
    assert_eq!(seen.code, Some(0), "{case}: {}", seen.stdout);
    assert!(
        seen.stdout.contains("test result: ok. 1 passed;"),
        "{case}: the child ran its case: {}",
        seen.stdout
    );
}

mod binding_and_drain;
mod logging_bounds;
mod notices_and_first_frame;
mod snapshots_and_refusals;
