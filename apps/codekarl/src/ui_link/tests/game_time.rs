//! Tests for `game.on_time` delivery, view-revision retention, re-arming drain and anti-starvation.

use super::*;

/// A UI VM running `script` with `game.on_time` and a `window.record` that notes `hour speed paused`, over a link with a
/// simulation slot the test publishes to.
pub(super) struct Timed {
    pub(super) harness: Harness,
    pub(super) link: CodekarlUi,
    pub(super) slot: Arc<SimSlot>,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}

pub(super) fn timed(script: &str, extras: Extras) -> Timed {
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let text: Vec<String> = arguments
                .iter()
                .flatten()
                .map(|value| match value {
                    ConfigValue::Integer(number) => number.to_string(),
                    ConfigValue::String(text) => text.clone(),
                    ConfigValue::Bool(flag) => flag.to_string(),
                    other => format!("{other:?}"),
                })
                .collect();
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(text.join(" "));
            Ok(Vec::new())
        })
    };
    let registered = Arc::new(AtomicBool::new(false));
    let views = Arc::new(game_api::ViewCache::default());
    let mut extras = extras;
    extras.functions.push(("record", record));
    extras.extensions.push(
        game_api::extension(
            Arc::clone(&registered),
            Arc::new(AtomicBool::new(false)),
            Arc::new(|| {}),
            crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
        )
        .function("culture", game_api::culture_function(Arc::clone(&views)))
        .function(
            "place",
            game_api::place_function(
                Arc::clone(&views),
                vec![],
                crate::place_names::PlaceNameSetting::default(),
            ),
        )
        .function(
            "events",
            game_api::events_function(
                Arc::clone(&views),
                vec![],
                crate::place_names::PlaceNameSetting::default(),
            ),
        ),
    );
    let harness = Harness::new(script, extras);
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let link = harness.ui.clone().with_sim(SimLink {
        views,
        controls: crate::game::controls::SimControls::new(sender),
        slot: Arc::clone(&slot),
        time_registered: registered,
        hover_registered: Arc::new(AtomicBool::new(false)),
        select_registered: Arc::new(AtomicBool::new(false)),
    });
    Timed {
        harness,
        link,
        slot,
        seen,
    }
}

impl Timed {
    pub(super) fn seen(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Runs the link's passes until `count` `game_time` calls have run, at most ten seconds.
    pub(super) fn pump_until(&mut self, count: usize) {
        let give_up = Instant::now() + Duration::from_secs(10);
        while self.seen().len() < count {
            let _ = self.link.take_answer();
            assert!(
                Instant::now() < give_up,
                "{} calls, not {count}",
                self.seen().len()
            );
            thread::yield_now();
        }
        // The last call's result is taken too.
        while self.link.outstanding() > 0 {
            let _ = self.link.take_answer();
            assert!(Instant::now() < give_up, "a call is still outstanding");
            thread::yield_now();
        }
    }
}

const ON_TIME: &str =
    "game.on_time(function(t) window.record(t.hour, t.speed, tostring(t.paused)) end)";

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

/// A snapshot that carries the economy view `view` under `revision`.
pub(super) fn snapshot_with_view(
    hour: u8,
    revision: u64,
    view: Arc<crate::game::view::EconomyView>,
) -> SimSnapshot {
    let mut snapshot = snapshot_at(hour, 1, None);
    snapshot.economy_revision = revision;
    snapshot.economy = Some(view);
    snapshot
}

/// A view of one place, `fixture`, with `workers` people working.
fn fixture_view(workers: u64) -> Arc<crate::game::view::EconomyView> {
    Arc::new(crate::game::view::EconomyView {
        places: vec![crate::game::view::PlaceView {
            id: "fixture".to_owned(),
            workers,
            ..crate::game::view::PlaceView::default()
        }],
        ..crate::game::view::EconomyView::default()
    })
}

/// The UI script of the view tests. Each `game_time` call reads the view of its own revision, and of the revision the call before
/// it carried (pending and pinned, or the last completed: served either way). An `Opened` event reads the newest revision the
/// script has seen, and then runs `probe` (Lua that may call `window.record`).
fn reads_views(probe: &str) -> String {
    format!(
        r"
    latest = 0
    local function refusal(revision)
      local ok, err = pcall(game.place, 'fixture', revision)
      if ok then return 'served' end
      return tostring(err):match('game%.place: [^\n]*')
    end
    game.on_time(function(t)
      local previous = latest
      latest = t.economy_revision
      window.hold()
      local own = tostring(game.place('fixture', t.economy_revision).workers)
      local before = 'none'
      if previous ~= 0 then before = tostring(game.place('fixture', previous).workers) end
      window.record('time', tostring(t.economy_revision), own, before)
    end)
    window.on_opened(function()
      window.record('opened', tostring(latest), tostring(game.place('fixture', latest).workers))
      {probe}
    end)
"
    )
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end regression proves a busy call drain rearms the changed hover"
)]
fn a_hover_changed_with_full_places_is_rearmed_when_the_drain_also_returns_a_frame_answer() {
    let gate = Gate::new();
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
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let value = match arguments.first().and_then(Option::as_ref) {
                Some(ConfigValue::Table(fields)) => match fields.get("name") {
                    Some(ConfigValue::String(name)) => name.clone(),
                    _ => "missing-name".to_owned(),
                },
                _ => "nil".to_owned(),
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(value);
            Ok(Vec::new())
        })
    };
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let reports = Arc::new(AtomicUsize::new(0));
    let harness = Harness::new(
        "game.on_time(function() window.hold() end)\n\
         game.on_hover(function(h) window.record(h) end)\n\
         frame.on_update(function() end)",
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![
                frame_extension(),
                game_api::extension(
                    Arc::clone(&time_registered),
                    Arc::clone(&hover_registered),
                    Arc::new(|| {}),
                    crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
                ),
            ],
            after_wake: Some({
                let reports = Arc::clone(&reports);
                Arc::new(move || {
                    reports.fetch_add(1, Ordering::SeqCst);
                })
            }),
            ..Extras::default()
        },
    );
    let map = crate::map_app::shared(crate::map_app::tests::window_case_hover_controller());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link =
        CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot: Arc::clone(&slot),
            time_registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });

    // Establish the unchanged nil delivery so the later marker hover is a distinct latest value.
    link.deliver_hover();
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "the baseline nil hover was not delivered"
        );
        thread::yield_now();
    }
    while link.outstanding() > 0 {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "the baseline hover result was not drained"
        );
        thread::yield_now();
    }
    seen.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();

    // Put the frame answer first in the result queue, then use the remaining two places for
    // held game_time calls. Change the controller hover only after those places are full, so
    // time and hover will both be waiting for the one place freed by the frame answer.
    link.post(update(1)).expect("frame update is posted first");
    slot.publish(snapshot_at(1, 1, None));
    link.deliver_updates();
    slot.publish(snapshot_at(2, 1, None));
    link.deliver_updates();
    assert_eq!(link.outstanding(), 3);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "game_time did not enter the hold"
        );
        thread::yield_now();
    }
    let result_baseline = reports.load(Ordering::SeqCst);

    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let mut tick = known_tick();
    tick.metrics.points = (400, 240);
    tick.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    tick.input.pointer_position = Some(pointer);
    tick.input.pointer_events = vec![
        PointerEvent::Scroll {
            position: pointer,
            amount: 15 * 256,
            unit: ScrollUnit::Points,
        },
        PointerEvent::Move(pointer),
    ];
    crate::map_app::lock(&map)
        .update(&tick)
        .expect("the direct controller replay succeeds");
    assert_eq!(
        crate::map_app::lock(&map)
            .hover()
            .as_ref()
            .map(|hover| hover.name.as_str()),
        Some("Fixture Town")
    );
    slot.publish(snapshot_at(3, 1, None));
    assert_eq!(link.outstanding(), 3);

    // No link polling while the owner completes the frame and blocks in game_time.
    gate.open();
    let deadline = Instant::now() + Duration::from_secs(5);
    while reports.load(Ordering::SeqCst) < result_baseline + 2 {
        assert!(
            Instant::now() < deadline,
            "the held game_time calls did not finish"
        );
        thread::yield_now();
    }

    // This intake returns the first frame answer while both time calls remain outstanding.
    // The newer time snapshot and changed hover now compete for exactly one freed place.
    let answer = link
        .take_answer()
        .expect("the first frame update answer is ready");
    assert!(matches!(answer.event, UiEvent::Update(_)));
    let rearmed = link.outstanding_names();
    gate.open();
    assert_eq!(
        rearmed,
        [
            game_api::GAME_TIME,
            game_api::GAME_TIME,
            game_api::GAME_HOVER,
        ],
        "a steady stream of fresh time snapshots must not take the only place ahead of hover"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        assert!(
            Instant::now() < deadline,
            "the waiting hover was stranded after intake"
        );
        thread::yield_now();
    }
    assert_eq!(
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_slice(),
        ["Fixture Town"]
    );
}

#[test]
fn a_stream_of_hover_changes_cannot_starve_a_waiting_game_time_delivery() {
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_time(function() end)\n\
         game.on_hover(function() end)\n\
         frame.on_update(function() end)",
        Extras {
            extensions: vec![
                frame_extension(),
                game_api::extension(
                    Arc::clone(&time_registered),
                    Arc::clone(&hover_registered),
                    Arc::new(|| {}),
                    crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
                ),
            ],
            ..Extras::default()
        },
    );
    let map = crate::map_app::shared(crate::map_app::tests::window_case_hover_controller());
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link =
        CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot: Arc::clone(&slot),
            time_registered,
            hover_registered,
            select_registered: Arc::new(AtomicBool::new(false)),
        });

    // The first frame is the ready answer at the head of the VM queue. A marker hover is
    // delivered after it, making time the next fair choice when that frame frees one place.
    link.post(update(1)).expect("first frame is posted");
    let pointer = PointerPosition {
        x: 200 * 256,
        y: 120 * 256,
    };
    let mut marker = known_tick();
    marker.metrics.points = (400, 240);
    marker.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    marker.input.pointer_position = Some(pointer);
    marker.input.pointer_events = vec![PointerEvent::Move(pointer)];
    crate::map_app::lock(&map)
        .update(&marker)
        .expect("the marker hover is produced");
    link.deliver_updates();
    assert_eq!(link.outstanding_names(), ["frame_update", "game_hover"]);

    link.post(update(3))
        .expect("second frame fills the last place");
    slot.publish(snapshot_at(1, 1, None));

    // Keep changing the latest hover while all places are occupied. The already-posted hover
    // remains in flight, so the latest hover cannot be sent until that result is drained.
    let mut latest = known_tick();
    latest.metrics.points = (400, 240);
    latest.metrics.pixels = PixelSize {
        width: 800,
        height: 480,
    };
    for position in [
        PointerPosition {
            x: 700 * 256,
            y: 400 * 256,
        },
        pointer,
        PointerPosition {
            x: 700 * 256,
            y: 400 * 256,
        },
    ] {
        latest.input.pointer_position = Some(position);
        latest.input.pointer_events = vec![PointerEvent::Move(position)];
        crate::map_app::lock(&map)
            .update(&latest)
            .expect("the latest hover change is valid");
    }
    assert!(crate::map_app::lock(&map).hover().is_none());
    assert_eq!(link.outstanding(), 3);

    let deadline = Instant::now() + Duration::from_secs(5);
    let answer = loop {
        if let Some(answer) = link.take_answer() {
            break answer;
        }
        assert!(
            Instant::now() < deadline,
            "the ready frame answer did not arrive"
        );
        thread::yield_now();
    };
    assert!(matches!(answer.event, UiEvent::Update(_)));
    assert_eq!(
        link.outstanding_names(),
        ["frame_update", game_api::GAME_TIME, "game_hover"],
        "a stream of hover changes must not take the only place ahead of game_time"
    );
}

#[test]
fn a_game_time_failure_met_after_the_loop_is_returned_by_the_late_paths_and_nothing_new_is_posted()
{
    let mut timed = timed(
        "game.on_time(function(t) window.record(t.hour) error('late boom') end)",
        Extras::default(),
    );
    timed.slot.publish(snapshot_at(1, 1, None));
    let _ = timed.link.take_answer();
    let give_up = Instant::now() + Duration::from_secs(10);
    while timed.seen().is_empty() {
        assert!(Instant::now() < give_up, "the call did not run");
        thread::yield_now();
    }
    // The loop is over: a newer snapshot is not posted by the late paths, and the failure is returned once.
    timed.slot.publish(snapshot_at(2, 1, None));
    // The call's result may still be on its way: the fold is repeated until it has it.
    let mut failures = Vec::new();
    while failures.is_empty() {
        failures = timed.link.take_remaining_failures();
        assert!(Instant::now() < give_up, "the failure did not arrive");
        thread::yield_now();
    }
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(
        failures[0].starts_with("ui callback game_time failed: "),
        "{failures:?}"
    );
    assert!(failures[0].contains("late boom"), "{failures:?}");
    assert_eq!(timed.link.outstanding(), 0);
    assert_eq!(timed.seen(), ["1"]);
    assert!(timed.link.take_remaining_failures().is_empty());
}
