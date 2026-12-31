//! `game_select` registration/retry delivery and call-limit full refusal tests.

use super::*;

#[test]
fn game_select_delivers_the_latest_current_selection_once_on_registration() {
    let seen: Arc<std::sync::Mutex<Vec<BTreeMap<String, ConfigValue>>>> = Arc::default();
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let Some(Some(ConfigValue::Table(fields))) = arguments.first() else {
                return Err("game_select did not receive its selection table".to_owned());
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(fields.clone());
            Ok(Vec::new())
        })
    };
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let select_registered = Arc::new(AtomicBool::new(false));
    let harness = Harness::new(
        "game.on_select(function(selection) window.record(selection) end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![game_api::extension_with_select(
                Arc::clone(&time_registered),
                Arc::clone(&hover_registered),
                Arc::clone(&select_registered),
                Arc::new(|| {}),
                crate::game::controls::SimControls::new(std::sync::mpsc::channel().0),
            )],
            ..Extras::default()
        },
    );
    let mut controller = crate::map_app::tests::hover_controller();
    crate::map_app::tests::select_fixture(&mut controller);
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.seq),
        Some(1)
    );
    crate::map_app::tests::select_fixture(&mut controller);
    assert_eq!(
        controller
            .selection()
            .as_ref()
            .map(|selection| selection.seq),
        Some(2)
    );
    let map = crate::map_app::shared(controller);
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), map).with_sim(SimLink {
        views: Arc::default(),
        controls: crate::game::controls::SimControls::new(sender),
        slot: SimSlot::new(Arc::new(|| {})),
        time_registered,
        hover_registered,
        select_registered: Arc::clone(&select_registered),
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !select_registered.load(Ordering::SeqCst) {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "on_select registration was not observed"
        );
        thread::yield_now();
    }
    assert!(link.deliver_select());
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(Instant::now() < deadline, "game_select was not delivered");
        thread::yield_now();
    }
    let calls = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].get("seq"), Some(&ConfigValue::Integer(2)));
    assert_eq!(
        calls[0].get("id"),
        Some(&ConfigValue::String("fixture-town".to_owned()))
    );
    assert_eq!(
        calls[0].get("name"),
        Some(&ConfigValue::String("Fixture Town".to_owned()))
    );
    assert_eq!(
        calls[0].get("kind"),
        Some(&ConfigValue::String("test".to_owned()))
    );
    assert_eq!(calls[0].get("size"), Some(&ConfigValue::Integer(1)));
    assert!(
        !link.deliver_select(),
        "an unchanged sequence is not reposted"
    );
}

#[test]
fn game_select_retries_after_full_and_posts_only_the_latest_selection() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let seen = Arc::new(std::sync::Mutex::new(Vec::<i64>::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            let Some(Some(ConfigValue::Table(fields))) = arguments.first() else {
                return Err("game_select did not receive a sequence".to_owned());
            };
            let Some(ConfigValue::Integer(seq)) = fields.get("seq") else {
                return Err("game_select did not receive an integer sequence".to_owned());
            };
            seen.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push(*seq);
            Ok(Vec::new())
        })
    };
    let select_registered = Arc::new(AtomicBool::new(false));
    let time_registered = Arc::new(AtomicBool::new(false));
    let hover_registered = Arc::new(AtomicBool::new(false));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let harness = Harness::new(
        "game.on_select(function(selection) window.record(selection) end)\nwindow.on_opened(function() window.hold() end)",
        Extras {
            functions: vec![("hold", hold), ("record", record)],
            extensions: vec![game_api::extension_with_select(
                Arc::clone(&time_registered),
                Arc::clone(&hover_registered),
                Arc::clone(&select_registered),
                Arc::new(|| {}),
                crate::game::controls::SimControls::new(sender.clone()),
            )],
            ..Extras::default()
        },
    );
    let mut controller = crate::map_app::tests::hover_controller();
    crate::map_app::tests::select_fixture(&mut controller);
    crate::map_app::tests::select_fixture(&mut controller);
    let map = crate::map_app::shared(controller);
    let mut link = CodekarlUi::with_map(harness.ui.slot.clone(), map).with_sim(SimLink {
        views: Arc::default(),
        controls: crate::game::controls::SimControls::new(sender),
        slot: SimSlot::new(Arc::new(|| {})),
        time_registered,
        hover_registered,
        select_registered: Arc::clone(&select_registered),
    });

    // Observe callback registration through the public post path, then fill all call places
    // with held callbacks. Selection seq 2 must be retained for a later retry.
    link.post(update(1)).expect("registration update posted");
    for _ in 0..UI_CALL_LIMIT - 1 {
        link.post(UiEvent::Opened)
            .expect("held lifecycle call fits");
    }
    assert_eq!(link.outstanding(), UI_CALL_LIMIT);
    assert!(
        !link.deliver_select(),
        "Full defers, but does not consume, selection"
    );
    gate.open();
    let deadline = Instant::now() + Duration::from_secs(10);
    while link.outstanding() != 0 {
        let _ = link.take_answer();
        assert!(Instant::now() < deadline, "held calls did not drain");
        thread::yield_now();
    }
    while seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .is_empty()
    {
        let _ = link.take_answer();
        assert!(
            Instant::now() < deadline,
            "retried game_select was not delivered"
        );
        thread::yield_now();
    }
    assert_eq!(
        *seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        [2],
        "only the latest sequence is delivered after Full"
    );
    assert!(
        !link.deliver_select(),
        "the delivered sequence is not duplicated"
    );
}

#[test]
fn posting_beyond_the_call_limit_is_full_and_nothing_is_sent() {
    let gate = Gate::new();
    let hold: HostFunction = {
        let gate = Arc::clone(&gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.hold() end)"),
        Extras {
            functions: vec![("hold", hold)],
            after_wake: None,
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    // The limit is 4 calls in flight (a call counts until its result is taken).
    for _ in 0..4 {
        link.post(UiEvent::Opened).expect("within the limit");
    }
    assert_eq!(link.post(UiEvent::Opened), Err(PostError::Full));
    assert_eq!(link.outstanding(), 4, "the refused call was not sent");
    gate.open();
    for _ in 0..4 {
        let _ = answer(&mut link);
    }
    link.post(UiEvent::Opened).expect("room again");
    let _ = answer(&mut link);
}
