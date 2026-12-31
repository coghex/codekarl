//! Format notice delivery, isolated saturated-logger pressure cases, and first-frame record tests.

use super::*;

#[test]
fn the_notice_is_logged_once_with_its_exact_text() {
    let scenario = scenario();
    let mut run = started(with_notice());
    let _ = run.adapter.take_report();
    run.adapter.set_clear([0.5, 0.5, 0.5]);
    run.adapter.request_redraw();
    let _ = run.adapter.take_report();
    let records = scenario.records();
    assert_eq!(count(&records, NOTICE), 1, "{records:?}");
    assert!(
        records
            .iter()
            .any(|record| record.contains("WARN") && record.contains("render: textured quad")),
        "a warn record in category render: {records:?}"
    );
}

#[test]
fn no_notice_means_no_record() {
    let scenario = scenario();
    let mut run = started(Script::default());
    let _ = run.adapter.take_report();
    let records = scenario.records();
    assert_eq!(count(&records, "not UNORM"), 0, "{records:?}");
}

/// A script whose presenter has its notice only inside the end observation, and ends as asked.
fn notice_at_end_script(proven: bool) -> Script {
    Script {
        notice_at_end: Some("R16G16B16A16_SFLOAT".to_owned()),
        presenter: if proven {
            PresenterScript::default()
        } else {
            PresenterScript {
                end: End::Unproven("no cleanup result".to_owned()),
                ..PresenterScript::default()
            }
        },
        ..Script::default()
    }
}

/// What a notice that becomes available inside `poll_end` must do, whether the end is proven or not: it is admitted (the one thing the
/// logger counts for it) and logged once.
pub(super) fn notice_at_end(proven: bool) {
    let scenario = scenario();
    let mut run = started(notice_at_end_script(proven));
    let hold = park_the_writer(&scenario);
    let before = counts();
    assert_eq!(
        before.queued, 0,
        "the parked writer left an empty queue with room"
    );
    let ended = end_of(&mut run, Duration::from_millis(50));
    if proven {
        assert_eq!(ended, Some(CleanupResult::Proven));
    } else {
        assert!(
            matches!(ended, Some(CleanupResult::Unproven { .. })),
            "{ended:?}"
        );
    }
    let after = counts();
    assert_eq!(
        (after.queued, after.dropped),
        (1, before.dropped),
        "the notice was admitted and nothing was dropped"
    );
    drop(hold);
    let records = scenario.records();
    assert_eq!(count(&records, NOTICE), 1, "{records:?}");
    let log = events(&run.log);
    assert!(log.contains(&"notice taken".to_owned()), "{log:?}");
    if proven {
        assert!(
            at(&log, "notice taken") < at(&log, "presenter dropped"),
            "the notice was taken before the handle was released: {log:?}"
        );
    } else {
        assert!(
            !log.contains(&"presenter dropped".to_owned()),
            "an unproven end keeps the handle: {log:?}"
        );
    }
}

/// The reproduction: the logger full behind its parked writer when `poll_end` takes the notice. The one non-waiting attempt is refused
/// and the end gives the record up with the handle released all the same: the drop the logger counts is the notice's (nothing else
/// writes here), and the queue still holds exactly the filler.
pub(super) fn notice_given_up_when_the_logger_is_full() {
    let scenario = scenario();
    let mut run = started(notice_at_end_script(true));
    let hold = park_the_writer(&scenario);
    for _ in 0..CAPACITY {
        assert_eq!(
            ck_log::log_within!(
                ck_log::Level::Info,
                Instant::now() + Duration::from_secs(5),
                "test",
                "filler"
            ),
            ck_log::Admission::Queued,
            "room is made for it by nothing but the queue's own capacity"
        );
    }
    let full = counts();
    assert_eq!(full.queued, CAPACITY);
    assert_eq!(
        end_of(&mut run, Duration::from_millis(50)),
        Some(CleanupResult::Proven)
    );
    let after = counts();
    assert_eq!(after.queued, CAPACITY, "the notice was not admitted");
    assert_eq!(after.dropped, full.dropped + 1, "the notice was the drop");
    drop(hold);
    let records = scenario.records();
    assert_eq!(
        count(&records, NOTICE),
        0,
        "dropped, not delayed: {records:?}"
    );
    let log = events(&run.log);
    assert!(
        at(&log, "notice taken") < at(&log, "presenter dropped"),
        "the handle was released all the same: {log:?}"
    );
}

/// Traffic between the sink closing and the marker: a record of someone else's was taken by the writer, which parked on it, and the
/// ordinary queue then filled behind it, so the marker cannot be admitted. The shared set-up must recognise the parked writer and go on
/// (it used to wait out its marker and panic with the sink held).
pub(super) fn the_writer_parked_on_traffic_before_the_marker() {
    let scenario = scenario();
    let hold = close_sink();
    // A record of someone else's, admitted with a deadline (the writer may be looking at the queue as the sink closes).
    assert_eq!(
        ck_log::log_within!(
            ck_log::Level::Info,
            Instant::now() + Duration::from_secs(5),
            "test",
            "someone else's"
        ),
        ck_log::Admission::Queued
    );
    await_parked(Duration::from_secs(10));
    for _ in 0..CAPACITY {
        assert_eq!(
            ck_log::try_log!(ck_log::Level::Info, "test", "filler"),
            ck_log::Admission::Queued,
            "no lock is held against it"
        );
    }
    let parked = park_the_writer(&scenario);
    assert_eq!(counts().queued, CAPACITY, "the queue is as it was left");
    drop((parked, hold));
}

/// The handshake on a clean logger: the writer is parked by one admitted marker, which the writer then holds in its batch, so the queue
/// is empty and nothing was dropped (a dropped marker would leave a drop summary for the writer to park on, and its retry queued).
pub(super) fn the_writer_parks_on_one_admitted_marker_with_nothing_dropped() {
    let scenario = scenario();
    let before = counts();
    let hold = park_the_writer(&scenario);
    let after = counts();
    assert_eq!(
        (after.queued, after.dropped),
        (0, before.dropped),
        "an empty queue and no drop behind the parked writer"
    );
    drop(hold);
}

/// Full means that an ordinary record willing to wait for room is refused at its deadline, not that the logger's count of queued records
/// has reached the capacity (it counts a reserved error too): seven ordinary records leave room, eight do not.
pub(super) fn full_is_an_ordinary_record_refused_after_waiting() {
    let scenario = scenario();
    let hold = park_the_writer(&scenario);
    let wait = || Instant::now() + Duration::from_millis(20);
    for _ in 0..CAPACITY - 1 {
        assert_eq!(
            ck_log::log_within!(ck_log::Level::Info, wait(), "test", "filler"),
            ck_log::Admission::Queued
        );
    }
    assert_eq!(counts().queued, CAPACITY - 1);
    assert_eq!(
        ck_log::log_within!(ck_log::Level::Warn, wait(), "test", "probe"),
        ck_log::Admission::Queued,
        "with seven there is room for a record that waits for it"
    );
    assert_eq!(
        ck_log::log_within!(ck_log::Level::Warn, wait(), "test", "probe"),
        ck_log::Admission::Dropped,
        "with eight there is none, however long it waits"
    );
    assert_eq!(counts().queued, CAPACITY, "and the logger counts the eight");
    drop(hold);
}

#[test]
fn a_notice_that_becomes_available_during_poll_end_is_logged_before_the_handle_is_released_proven()
{
    in_a_process_of_its_own("proven");
}

#[test]
fn a_notice_that_becomes_available_during_poll_end_is_logged_before_the_handle_is_retained_unproven()
 {
    in_a_process_of_its_own("unproven");
}

/// CK-444, the reproduction: a logger that is full when `poll_end` takes the notice refuses it, the end gives it up counted, and the
/// handle is released all the same. This is what the two tests above lost when another test of the process held the queue full at that
/// moment; here the case holds it, in a process of its own, so it happens every time and the one new drop is the notice's.
#[test]
fn a_saturated_logger_makes_poll_end_give_up_the_notice_it_takes_at_the_end() {
    in_a_process_of_its_own("full");
}

/// The shared set-up, in a process of its own: the writer parked on someone else's record before the marker, and what "full" means.
#[test]
fn the_shared_pressure_set_up_parks_a_writer_that_traffic_parked_and_calls_a_queue_full_by_its_refusals()
 {
    in_a_process_of_its_own("traffic");
    in_a_process_of_its_own("clean");
    in_a_process_of_its_own("ordinary");
}

/// The logger of this process full and held shut, as another test's records leave it, changes nothing for the cases that have a
/// process of their own.
pub(super) fn a_saturated_logger_in_this_process_does_not_reach_the_notice_cases_case() {
    let scenario = scenario();
    let _hold = hold_sink_and_fill_the_queue(&scenario);
    in_a_process_of_its_own("proven");
    in_a_process_of_its_own("unproven");
    in_a_process_of_its_own("full");
}

/// The logger of this process full and held shut, as another test's records leave it, changes nothing for the cases that have a
/// process of their own.
#[test]
fn a_saturated_logger_in_this_process_does_not_reach_the_notice_cases() {
    in_a_process_of_its_own(
        "a_saturated_logger_in_this_process_does_not_reach_the_notice_cases_case",
    );
}

pub(super) fn a_saturated_logger_refuses_the_record_which_is_retried_while_the_run_is_active_case()
{
    let scenario = scenario();
    let mut run = started(with_notice());
    {
        let _hold = hold_sink_and_fill_the_queue(&scenario);
        let started = Instant::now();
        run.adapter.set_clear([0.1, 0.1, 0.1]);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the logger never makes a call wait"
        );
        assert!(
            run.adapter.notice.is_some(),
            "the refused record is kept to be tried again"
        );
    }
    // The sink is open again: the next call logs it, once.
    run.adapter.request_redraw();
    let mut tries = 0;
    while run.adapter.notice.is_some() && tries < 200 {
        run.adapter.request_redraw();
        std::thread::sleep(Duration::from_millis(5));
        tries += 1;
    }
    assert!(run.adapter.notice.is_none(), "it was logged in the end");
    let records = scenario.records();
    assert_eq!(count(&records, NOTICE), 1, "{records:?}");
}

#[test]
fn a_saturated_logger_refuses_the_record_which_is_retried_while_the_run_is_active() {
    in_a_process_of_its_own(
        "a_saturated_logger_refuses_the_record_which_is_retried_while_the_run_is_active_case",
    );
}

pub(super) fn a_saturated_logger_makes_an_end_path_give_the_record_up_without_waiting_case() {
    let scenario = scenario();
    let mut run = started(with_notice());
    let began = Instant::now();
    {
        let _hold = hold_sink_and_fill_the_queue(&scenario);
        assert_eq!(
            end_of(&mut run, Duration::from_millis(200)),
            Some(CleanupResult::Proven)
        );
        assert!(
            run.adapter.notice.is_none(),
            "an end path gives a refused record up"
        );
    }
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "nothing waited for the logger"
    );
    let records = scenario.records();
    assert_eq!(
        count(&records, NOTICE),
        0,
        "the record was dropped, not delayed: {records:?}"
    );
}

#[test]
fn a_saturated_logger_makes_an_end_path_give_the_record_up_without_waiting() {
    in_a_process_of_its_own(
        "a_saturated_logger_makes_an_end_path_give_the_record_up_without_waiting_case",
    );
}

#[test]
fn the_first_frame_record_names_the_drawn_generation_once() {
    let scenario = scenario();
    let mut run = started(Script {
        drawn_generation: Some(7),
        ..Script::default()
    });
    assert_eq!(
        run.adapter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    let _ = run.adapter.take_report();
    let _ = run.adapter.take_report();
    let records = scenario.records();
    assert_eq!(
        count(&records, "render: first frame drawn, generation 7"),
        1,
        "{records:?}"
    );
    assert!(
        records
            .iter()
            .any(|record| record.contains("DEBUG") && record.contains("first frame drawn")),
        "a debug record: {records:?}"
    );
}

/// The first-frame record takes a wait before the stop request and never after it (the teardown's late reports); the late record
/// is written without a wait, so the queue may drop it. Counted by the progress helper's seam, no clock. The late case sets the
/// pending flag by hand, as a first-frame report the loop took after `request_stop` would.
#[test]
fn the_first_frame_record_takes_a_wait_before_the_stop_request_and_none_after_it() {
    use crate::lifecycle::wait_seam::waits_taken;
    let scenario = scenario();
    let mut early = started(Script {
        drawn_generation: Some(7),
        ..Script::default()
    });
    let waits = waits_taken();
    assert_eq!(
        early.adapter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    assert!(
        waits_taken() > waits,
        "before the stop request the first-frame record waits for the logger"
    );
    let mut late = started(Script {
        drawn_generation: Some(8),
        ..Script::default()
    });
    late.adapter.request_stop();
    let waits = waits_taken();
    late.adapter.first_frame_pending = true;
    let _ = late.adapter.take_report();
    assert_eq!(
        waits_taken(),
        waits,
        "after the stop request the first-frame record takes no wait"
    );
    let records = scenario.records();
    assert_eq!(
        count(&records, "render: first frame drawn, generation 7"),
        1,
        "{records:?}"
    );
    // The late record is written without a wait, so under load the bounded log queue may drop it (counted, as the `try_log`
    // controls below assert). The contract is that it takes no wait and is never written twice, not that it is delivered.
    assert!(
        count(&records, "render: first frame drawn, generation 8") <= 1,
        "the late record is written at most once: {records:?}"
    );
}

#[test]
fn a_presenter_without_a_drawn_generation_writes_no_first_frame_record() {
    let scenario = scenario();
    let mut run = started(Script::default());
    assert_eq!(
        run.adapter.take_report(),
        Some(PresenterReport::FirstFrameQueued)
    );
    let _ = scenario.records();
    assert_eq!(
        count(&scenario.records(), "first frame drawn, generation 7"),
        0
    );
}
