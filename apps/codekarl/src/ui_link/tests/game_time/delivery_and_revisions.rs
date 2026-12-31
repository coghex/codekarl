//! Snapshot delivery, deduplication, view revisions, retirement, and callback failure tests.

use super::*;

#[test]
fn load_world_and_event_rows_reach_ui_even_when_the_first_snapshot_is_replaced() {
    let (before, loaded, later) = crate::game::tests::core_behaviour::event_load_snapshots();
    assert_eq!(before.events.len(), 10);
    assert_eq!(loaded.events.len(), 2);
    assert!(loaded.events_revision > before.events_revision);
    let mut delivery = timed(
        "game.on_time(function(t) local rows = game.events(t.events_revision); window.record(t.world, t.events_revision, #rows, rows[1].knots) end)",
        Extras::default(),
    );
    delivery.slot.publish(before.clone());
    delivery.pump_until(1);
    delivery.slot.publish(loaded.clone());
    delivery.pump_until(2);
    assert_eq!(
        delivery.seen(),
        [
            format!("{} {} 10 44", before.world, before.events_revision),
            format!("{} {} 2 30", loaded.world, loaded.events_revision),
        ]
    );
    let mut latest = timed(
        "game.on_time(function(t) local rows = game.events(t.events_revision); window.record(t.world, t.events_revision, #rows, rows[1].knots) end)",
        Extras::default(),
    );
    latest.slot.publish(before.clone());
    latest.pump_until(1);
    latest.slot.publish(loaded.clone());
    latest.slot.publish(later.clone()); // The subsequent tick replaces the load before the link reads its slot.
    latest.pump_until(2);
    assert_eq!(
        latest.seen(),
        [
            format!("{} {} 10 44", before.world, before.events_revision),
            format!("{} {} 2 30", later.world, later.events_revision),
        ]
    );
}

#[test]
fn a_changed_snapshot_is_delivered_once_and_an_unchanged_one_not_at_all() {
    let mut timed = timed(ON_TIME, Extras::default());
    timed
        .slot
        .publish(snapshot_at(14, 1, Some(PauseReason::Load)));
    timed.pump_until(1);
    assert_eq!(timed.seen(), ["14 1 load"]);
    // The same displayed state, published again: nothing is posted.
    timed
        .slot
        .publish(snapshot_at(14, 1, Some(PauseReason::Load)));
    for _ in 0..5 {
        let _ = timed.link.take_answer();
    }
    assert_eq!(timed.link.outstanding(), 0);
    assert_eq!(timed.seen().len(), 1);
    // A tick that changes the hour, a speed picked while paused, and a pause for another reason each deliver once.
    timed
        .slot
        .publish(snapshot_at(15, 1, Some(PauseReason::Load)));
    timed.pump_until(2);
    timed
        .slot
        .publish(snapshot_at(15, 3, Some(PauseReason::Load)));
    timed.pump_until(3);
    timed.slot.publish(snapshot_at(15, 3, None));
    timed.pump_until(4);
    assert_eq!(
        timed.seen(),
        ["14 1 load", "15 1 load", "15 3 load", "15 3 false"]
    );
}

#[test]
fn with_the_call_places_full_the_delivery_is_retried_and_only_the_latest_is_posted() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let script = format!("{ON_TIME}\nwindow.on_opened(function() window.hold() end)");
    let mut timed = timed(
        &script,
        Extras {
            functions: vec![("hold", hold)],
            ..Extras::default()
        },
    );
    // Three held calls leave the one place reserved for lifecycle posts: nothing may be delivered.
    for _ in 0..3 {
        timed.link.post(UiEvent::Opened).expect("within the limit");
    }
    timed
        .slot
        .publish(snapshot_at(1, 1, Some(PauseReason::Load)));
    let _ = timed.link.take_answer();
    timed.slot.publish(snapshot_at(2, 5, None));
    let _ = timed.link.take_answer();
    assert!(timed.seen().is_empty());
    assert_eq!(timed.link.outstanding(), 3);
    // The places free up: the retry posts the latest snapshot, and the older one is never posted.
    gate.open();
    timed.pump_until(1);
    assert_eq!(timed.seen(), ["2 5 false"]);
    for _ in 0..5 {
        let _ = timed.link.take_answer();
    }
    assert_eq!(timed.seen().len(), 1);
}

/// The held-UI witness (design §6): the UI VM is held inside the first of three `game_time` calls while the link has handed it
/// three snapshots with three different views. Each call, when it runs, reads the view of its own revision however much newer
/// the link's latest is, and the one before it; a selection-like event after them (here `Opened`) reads the newest revision the
/// script has seen.
#[test]
fn three_pending_game_time_calls_each_read_their_own_view_and_a_later_event_reads_the_newest() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let mut timed = timed(
        &reads_views(""),
        Extras {
            functions: vec![("hold", hold)],
            ..Extras::default()
        },
    );
    for revision in 1..=3_u64 {
        let hour = u8::try_from(revision).unwrap();
        timed.slot.publish(snapshot_with_view(
            hour,
            revision,
            fixture_view(revision * 10),
        ));
        let _ = timed.link.take_answer();
    }
    assert_eq!(timed.link.outstanding(), 3, "three held calls");
    // The lifecycle place is free: the event waits behind the three calls, as a selection would.
    timed
        .link
        .post(UiEvent::Opened)
        .expect("the reserved place");
    gate.open();
    timed.pump_until(4);
    assert_eq!(
        timed.seen(),
        [
            "time 1 10 none",
            "time 2 20 10",
            "time 3 30 20",
            "opened 3 30"
        ]
    );
}

/// A revision is refused as retired as soon as a later `game_time` call completes, with the cache nowhere near full, and one the
/// link never delivered is refused as missing.
#[test]
fn a_revision_is_retired_when_a_later_game_time_call_completes_and_not_before() {
    let gate = Gate::new();
    gate.open();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let probe = "window.record('refusals', refusal(1), refusal(2), refusal(99))";
    let mut timed = timed(
        &reads_views(probe),
        Extras {
            functions: vec![("hold", hold)],
            ..Extras::default()
        },
    );
    timed
        .slot
        .publish(snapshot_with_view(1, 1, fixture_view(10)));
    timed.pump_until(1);
    // Only the first has completed: it is the last completed, and served.
    timed.link.post(UiEvent::Opened).expect("posted");
    timed.pump_until(3);
    assert_eq!(
        &timed.seen()[1..],
        [
            "opened 1 10",
            "refusals served game.place: revision 2 is missing game.place: revision 99 is missing"
        ]
    );
    // The second completes: the first is refused at once, though the cache holds two views at most.
    timed
        .slot
        .publish(snapshot_with_view(2, 2, fixture_view(20)));
    timed.pump_until(4);
    timed.link.post(UiEvent::Opened).expect("posted");
    timed.pump_until(6);
    assert_eq!(
        &timed.seen()[4..],
        [
            "opened 2 20",
            "refusals game.place: revision 1 is retired served game.place: revision 99 is missing"
        ]
    );
}

#[test]
fn without_a_registered_callback_nothing_is_posted() {
    let mut timed = timed("", Extras::default());
    timed.slot.publish(snapshot_at(9, 2, None));
    for _ in 0..5 {
        let _ = timed.link.take_answer();
    }
    assert_eq!(timed.link.outstanding(), 0);
    assert!(timed.seen().is_empty());
}

#[test]
fn a_failing_game_time_callback_is_the_links_terminal_failure() {
    let mut timed = timed(
        "game.on_time(function() error('readout exploded') end)",
        Extras::default(),
    );
    timed.slot.publish(snapshot_at(9, 2, None));
    let give_up = Instant::now() + Duration::from_secs(10);
    while !timed.link.is_disconnected() {
        let _ = timed.link.take_answer();
        assert!(Instant::now() < give_up, "the failure did not arrive");
        thread::yield_now();
    }
    let failure = timed.link.failure().expect("a failure");
    assert!(
        failure.starts_with("ui callback game_time failed: "),
        "{failure}"
    );
    assert!(failure.contains("readout exploded"), "{failure}");
    drop(timed.harness);
}

#[test]
fn delivery_is_re_armed_by_the_pass_that_drains_the_results_which_freed_the_places() {
    let gate = Gate::new();
    // Set by the first held call on the owner thread, before it waits at the gate.
    let entered = Arc::new(AtomicBool::new(false));
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        let entered = Arc::clone(&entered);
        Arc::new(move |_| {
            entered.store(true, Ordering::SeqCst);
            gate.wait();
            Ok(Vec::new())
        })
    };
    let script = "game.on_time(function(t) window.hold() window.record(t.hour) end)";
    // Each report the VM sends (a call's result) is counted: the completion witness of a call, which `window.record` is not,
    // since it runs before the callback returns.
    let reports = Arc::new(AtomicUsize::new(0));
    let mut timed = timed(
        script,
        Extras {
            functions: vec![("hold", hold)],
            after_wake: Some({
                let reports = Arc::clone(&reports);
                Arc::new(move || {
                    reports.fetch_add(1, Ordering::SeqCst);
                })
            }),
            ..Extras::default()
        },
    );
    // Three held `game_time` calls fill the places outside the reserved one; the fourth snapshot waits.
    for hour in 1..=3 {
        timed.slot.publish(snapshot_at(hour, 1, None));
        let _ = timed.link.take_answer();
    }
    assert_eq!(timed.link.outstanding(), 3);
    timed.slot.publish(snapshot_at(4, 1, None));
    let _ = timed.link.take_answer();
    assert_eq!(timed.link.outstanding(), 3, "no place for the fourth");
    // The baseline of the report count is read only once the first call is held at the gate. The owner thread sent its
    // start-up reports and ran their wake hooks before it took that call, and it is blocked in it now, so the count cannot
    // move until the gate opens: no late start-up wake can be counted as a call's report.
    let give_up = Instant::now() + Duration::from_secs(10);
    while !entered.load(Ordering::SeqCst) {
        assert!(Instant::now() < give_up, "the first call was not held");
        thread::yield_now();
    }
    let before = reports.load(Ordering::SeqCst);
    // The calls finish (the test waits for their reports without touching the link), and then ONE pass is all there is: it
    // drains the three results, and that pass alone must post the waiting snapshot.
    gate.open();
    let give_up = Instant::now() + Duration::from_secs(10);
    while reports.load(Ordering::SeqCst) < before + 3 {
        assert!(Instant::now() < give_up, "the calls did not finish");
        thread::yield_now();
    }
    assert_eq!(timed.seen(), ["1", "2", "3"]);
    assert!(timed.link.take_answer().is_none());
    assert_eq!(
        timed.link.outstanding(),
        1,
        "the waiting snapshot was posted by the draining pass"
    );
    timed.pump_until(4);
    assert_eq!(timed.seen(), ["1", "2", "3", "4"]);
}
