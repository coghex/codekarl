//! Tests for `frame_update` table encoding, sequence limits, typed entries, reserved slots and layer snapshots.

use super::*;

/// The stash after one tick of `input`.
fn stash_of(input: &InputSnapshot) -> InputStash {
    let mut stash = InputStash::default();
    stash.absorb(input);
    stash
}

/// What the loop does: the input tick of `input` first, then the update that is offered to the UI.
pub(super) fn post_after_tick(
    link: &mut CodekarlUi,
    event: UiEvent,
    input: InputSnapshot,
) -> Result<(), PostError> {
    let UiEvent::Update(update) = &event else {
        unreachable!("an update");
    };
    link.input(&InputTick {
        dt: update.dt,
        mode: ck_window::WindowMode::Windowed,
        metrics: update.metrics,
        input,
    })
    .expect("the tick is consumed");
    link.post(event)
}

fn flags(held: bool, pressed: bool, released: bool) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("held".to_owned(), ConfigValue::Bool(held)),
        ("pressed".to_owned(), ConfigValue::Bool(pressed)),
        ("released".to_owned(), ConfigValue::Bool(released)),
    ]))
}

fn edge(action: &str, kind: &str) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("action".to_owned(), ConfigValue::String(action.to_owned())),
        ("kind".to_owned(), ConfigValue::String(kind.to_owned())),
    ]))
}

/// The table of `update(sequence)`, written out (design §8.2).
fn expected_table(sequence: i64) -> ConfigValue {
    ConfigValue::Table(BTreeMap::from([
        ("dt".to_owned(), ConfigValue::Float(0.25)),
        ("elapsed".to_owned(), ConfigValue::Float(0.5)),
        ("sequence".to_owned(), ConfigValue::Integer(sequence)),
        ("width".to_owned(), ConfigValue::Integer(100)),
        ("height".to_owned(), ConfigValue::Integer(80)),
        ("pixel_width".to_owned(), ConfigValue::Integer(200)),
        ("pixel_height".to_owned(), ConfigValue::Integer(160)),
        (
            "actions".to_owned(),
            ConfigValue::Table(BTreeMap::from([
                ("move_left".to_owned(), flags(true, true, false)),
                ("move_up".to_owned(), flags(false, false, false)),
                ("reload_texture".to_owned(), flags(false, true, true)),
            ])),
        ),
        (
            "transitions".to_owned(),
            ConfigValue::Array(vec![
                edge("move_left", "press"),
                edge("reload_texture", "press"),
                edge("reload_texture", "release"),
            ]),
        ),
        ("overflow".to_owned(), ConfigValue::Bool(true)),
        ("reset".to_owned(), ConfigValue::Bool(false)),
        ("typed".to_owned(), ConfigValue::Array(Vec::new())),
        ("typed_lost".to_owned(), ConfigValue::Bool(false)),
        ("typed_epoch".to_owned(), ConfigValue::Integer(0)),
    ]))
}

#[test]
fn frame_update_pointer_has_literal_point_units_keys_and_overflow() {
    let position = PointerPosition { x: 384, y: -128 };
    let mut stash = InputStash::default();
    stash.absorb_pointer(
        Some(crate::input_stash::PointerView {
            position,
            held: true,
            over: Some("readout".to_owned()),
        }),
        [
            crate::input_stash::PointerViewEvent {
                kind: "down",
                position,
                key: Some("readout".to_owned()),
                inside: true,
                button: None,
                amount: None,
                unit: None,
                tag: None,
            },
            crate::input_stash::PointerViewEvent {
                kind: "scroll",
                position,
                key: Some("readout".to_owned()),
                inside: false,
                button: None,
                amount: Some(-128),
                unit: Some("lines"),
                tag: None,
            },
            crate::input_stash::PointerViewEvent {
                kind: "button_up",
                position,
                key: Some("readout".to_owned()),
                inside: true,
                button: Some("right"),
                amount: None,
                unit: None,
                tag: None,
            },
        ],
        true,
    );
    let UiEvent::Update(update_event) = update(31) else {
        unreachable!();
    };
    let ConfigValue::Table(fields) = update_table(&update_event, &stash).expect("table") else {
        panic!("update is a table");
    };
    let ConfigValue::Table(pointer) = &fields["pointer"] else {
        panic!("pointer is present");
    };
    assert_eq!(pointer["x"], ConfigValue::Float(1.5));
    assert_eq!(pointer["y"], ConfigValue::Float(-0.5));
    assert_eq!(pointer["held"], ConfigValue::Bool(true));
    assert_eq!(pointer["over"], ConfigValue::String("readout".to_owned()));
    assert_eq!(pointer["overflow"], ConfigValue::Bool(true));
    let ConfigValue::Array(events) = &pointer["events"] else {
        panic!("pointer events are an array");
    };
    assert_eq!(events.len(), 3);
    let ConfigValue::Table(button) = &events[2] else {
        panic!("button event is a table");
    };
    assert_eq!(button["kind"], ConfigValue::String("button_up".to_owned()));
    assert_eq!(button["button"], ConfigValue::String("right".to_owned()));
    assert!(!button.contains_key("amount") && !button.contains_key("unit"));
    let ConfigValue::Table(scroll) = &events[1] else {
        panic!("scroll event is a table");
    };
    assert_eq!(scroll["kind"], ConfigValue::String("scroll".to_owned()));
    assert_eq!(scroll["x"], ConfigValue::Float(1.5));
    assert_eq!(scroll["y"], ConfigValue::Float(-0.5));
    assert_eq!(scroll["key"], ConfigValue::String("readout".to_owned()));
    assert_eq!(scroll["amount"], ConfigValue::Float(-0.5));
    assert_eq!(scroll["unit"], ConfigValue::String("lines".to_owned()));
    // Every event says whether it was inside its key's published rectangles.
    let ConfigValue::Table(down) = &events[0] else {
        panic!("down event is a table");
    };
    assert_eq!(down["inside"], ConfigValue::Bool(true));
    assert_eq!(scroll["inside"], ConfigValue::Bool(false));
}

#[test]
fn an_update_is_the_frame_update_call_with_the_table_of_the_design() {
    // Negative control: a wrong name, a missing key, an unbound action left out or a transition's kind swapped
    // changes this exact value.
    assert_eq!(
        call_of(&update(5), &stash_of(&known_input())),
        Ok(("frame_update", vec![expected_table(5)]))
    );
    assert_eq!(name_of(&update(5)), FRAME_UPDATE);
}

#[test]
fn the_sequence_is_converted_exactly_up_to_i64_max_and_refused_beyond() {
    // Negative control: saturating (`unwrap_or(i64::MAX)`) or wrapping the conversion makes the first assertion
    // below fail (a callback would be given i64::MAX for 2^63) or the failure text absent.
    let top = u64::try_from(i64::MAX).expect("positive");
    assert_eq!(
        call_of(&update(top), &stash_of(&known_input())),
        Ok(("frame_update", vec![expected_table(i64::MAX)]))
    );
    let message =
        call_of(&update(top + 1), &InputStash::default()).expect_err("2^63 is not a Lua integer");
    assert!(message.contains(&(top + 1).to_string()), "{message}");
    assert!(message.contains("Lua integer"), "{message}");
    assert!(call_of(&update(u64::MAX), &InputStash::default()).is_err());
}

#[test]
fn an_unrepresentable_sequence_ends_the_link_with_a_failure_and_posts_no_callback() {
    let seen = Arc::new(std::sync::Mutex::new(0_u32));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |_| {
            *seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
            Ok(Vec::new())
        })
    };
    let harness = frame_harness("window.record(f)", vec![("record", record)]);
    let mut link = harness.ui.clone();
    let top = u64::try_from(i64::MAX).expect("positive");
    link.post(update(top))
        .expect("the largest sequence is posted");
    assert_eq!(answer(&mut link).answer, Answer::Returned);
    assert_eq!(link.post(update(top + 1)), Err(PostError::Disconnected));
    assert_eq!(link.outstanding(), 0, "nothing was sent to the VM");
    let failure = link.failure().expect("the link failed");
    assert!(failure.contains(&(top + 1).to_string()), "{failure}");
    assert!(link.is_disconnected());
    assert_eq!(
        *seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        1,
        "only the representable update reached a callback"
    );
}

#[test]
fn an_update_with_no_actions_and_no_transitions_has_empty_collections() {
    // A stash of an input with no actions and no transitions.
    let mut input = known_input();
    input.actions.clear();
    input.transitions.clear();
    input.overflow = false;
    let (_, arguments) = call_of(&update(1), &stash_of(&input)).expect("a call");
    let ConfigValue::Table(table) = &arguments[0] else {
        panic!("a table: {arguments:?}");
    };
    assert_eq!(table["actions"], ConfigValue::Table(BTreeMap::new()));
    assert_eq!(table["transitions"], ConfigValue::Array(Vec::new()));
}

#[test]
fn an_update_answer_ignores_the_values_and_maps_the_rest_like_the_other_callbacks() {
    let event = update(1);
    for values in [
        vec![],
        vec![Some(ConfigValue::Bool(true))],
        vec![Some(ConfigValue::Bool(false))],
        vec![Some(ConfigValue::Integer(3))],
    ] {
        assert_eq!(
            answer_of(&event, returned(values.clone())),
            Answer::Returned,
            "{values:?}: any return completes the update"
        );
    }
    assert_eq!(
        answer_of(&event, CallOutcome::NotRegistered),
        Answer::NotRegistered
    );
    assert_eq!(
        answer_of(
            &event,
            CallOutcome::Failed {
                message: "main.lua:3: boom".to_owned(),
                traceback: "stack traceback:\n\t[C]: in ?".to_owned(),
            }
        ),
        Answer::Failed {
            message:
                "ui callback frame_update failed: main.lua:3: boom\nstack traceback:\n\t[C]: in ?"
                    .to_owned()
        }
    );
}

/// A harness whose script registers a `frame_update` callback running `body` on the table `f`.
fn frame_harness(body: &str, functions: Vec<(&'static str, HostFunction)>) -> Harness {
    Harness::new(
        &format!("frame.on_update(function(f)\n{body}\nend)"),
        Extras {
            functions,
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    )
}

#[test]
fn a_real_vm_gets_the_table_a_script_reads_and_a_returning_callback_completes_the_update() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = frame_harness(
        "window.record(f)\nreturn 'ignored'",
        vec![("record", record)],
    );
    let mut link = harness.ui.clone();
    post_after_tick(&mut link, update(9), known_input()).expect("posted");
    let got = answer(&mut link);
    assert_eq!(got.answer, Answer::Returned);
    assert_eq!(got.event, update(9));
    let seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A real VM reads an empty list back as an empty table: the update's empty `typed` list (CK-314) is one.
    let mut expected = expected_table(9);
    if let ConfigValue::Table(fields) = &mut expected {
        fields.insert("typed".to_owned(), ConfigValue::Table(BTreeMap::new()));
    }
    assert_eq!(
        &*seen,
        &[expected],
        "the script read exactly the table of the design (a held and a tapped action, an unbound action present and false, the transitions in order, overflow and reset)"
    );
    assert_eq!(link.outstanding(), 0);
}

#[test]
fn the_update_carries_the_typed_entries_as_one_ordered_list_with_the_loss_and_the_epoch() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    // The script reads the three fields back as the strings a widget would see.
    let harness = frame_harness(
        "local parts = {}\n\
         for _, e in ipairs(f.typed) do parts[#parts + 1] = e.kind .. (e.text ~= nil and (':' .. e.text) or '') end\n\
         window.record(table.concat(parts, ',') .. '|' .. tostring(f.typed_lost) .. '|' .. f.typed_epoch)",
        vec![("record", record)],
    );
    let mut link = harness.ui.clone();
    let mut input = known_input();
    input.typed = vec![
        ck_window::TypedEntry::Char('a'),
        ck_window::TypedEntry::Char('\u{e1}'),
        ck_window::TypedEntry::Backspace,
        ck_window::TypedEntry::Enter,
        ck_window::TypedEntry::Tab,
        ck_window::TypedEntry::Backtab,
        ck_window::TypedEntry::Left,
        ck_window::TypedEntry::Right,
        ck_window::TypedEntry::Up,
        ck_window::TypedEntry::Down,
        ck_window::TypedEntry::Delete,
    ];
    input.typed_lost = true;
    input.typed_epoch = 5;
    post_after_tick(&mut link, update(3), input).expect("posted");
    assert_eq!(answer(&mut link).answer, Answer::Returned);
    let seen = seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(
        &*seen,
        &[ConfigValue::String(
            "char:a,char:\u{e1},backspace,enter,tab,backtab,left,right,up,down,delete|true|5"
                .to_owned()
        )]
    );
}

#[test]
fn an_unregistered_update_is_not_registered_and_a_raising_one_fails_with_its_traceback() {
    let harness = Harness::new("", Extras::default());
    let mut link = harness.ui.clone();
    link.post(update(1)).expect("posted");
    assert_eq!(answer(&mut link).answer, Answer::NotRegistered);

    let harness = frame_harness("error('update boom')", Vec::new());
    let mut link = harness.ui.clone();
    link.post(update(2)).expect("posted");
    let got = answer(&mut link);
    let Answer::Failed { message } = got.answer else {
        panic!("the callback raised: {:?}", got.answer);
    };
    assert!(
        message.starts_with("ui callback frame_update failed: "),
        "{message}"
    );
    assert!(message.contains("update boom"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert!(
        !link.is_disconnected(),
        "a raising callback leaves the VM serving"
    );
}

/// A harness whose registered callbacks all hold on `gate`, so the calls stay outstanding.
fn held_harness(gate: &Arc<Gate>) -> Harness {
    let hold: HostFunction = {
        let gate = Arc::clone(gate);
        Arc::new(move |_| {
            gate.wait();
            Ok(Vec::new())
        })
    };
    Harness::new(
        &format!(
            "{WINDOW}\nframe.on_update(function() window.hold() end)\n\
             window.on_close_request(function() window.hold() return true end)\n\
             window.on_opened(function() window.hold() end)"
        ),
        Extras {
            functions: vec![("hold", hold)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    )
}

#[test]
fn updates_leave_a_slot_for_close_and_lifecycle() {
    // Negative control: without the reservation, filling the slots with updates leaves no room, and the close
    // post below is `Full`.
    let gate = Gate::new();
    let harness = held_harness(&gate);
    let mut link = harness.ui.clone();
    for sequence in 1..=3 {
        link.post(update(sequence))
            .expect("within the reserved limit");
    }
    assert_eq!(
        link.post(update(4)),
        Err(PostError::Full),
        "limit - 1 calls outstanding: an update is refused"
    );
    assert_eq!(
        link.outstanding(),
        UI_CALL_LIMIT - 1,
        "the refused update was not sent to the VM"
    );
    // A close request, and `opened`, use the whole limit.
    link.post(CLOSE)
        .expect("the reserved slot is for the close request");
    assert_eq!(link.outstanding(), UI_CALL_LIMIT);
    assert_eq!(
        link.post(CLOSE),
        Err(PostError::Full),
        "the VM's limit itself"
    );
    gate.open();
    for _ in 0..UI_CALL_LIMIT {
        let _ = answer(&mut link);
    }
    // With fewer outstanding the update is posted, and the limit is the VM's again.
    link.post(update(5)).expect("room again");
    link.post(UiEvent::Opened)
        .expect("opened uses the whole limit");
    link.post(CLOSE).expect("and so does a close");
    link.post(UiEvent::Opened).expect("and the last slot");
    assert_eq!(link.post(update(6)), Err(PostError::Full));
    for _ in 0..UI_CALL_LIMIT {
        let _ = answer(&mut link);
    }
}

#[test]
fn an_update_is_refused_without_calling_the_vm_while_the_reserved_slot_is_all_that_is_left() {
    let gate = Gate::new();
    let harness = held_harness(&gate);
    let mut link = harness.ui.clone();
    for _ in 0..UI_CALL_LIMIT - 1 {
        link.post(UiEvent::Opened).expect("within the limit");
    }
    // The VM would take one more call, but not an update: the refusal is the link's own.
    assert_eq!(link.post(update(1)), Err(PostError::Full));
    assert_eq!(link.outstanding(), UI_CALL_LIMIT - 1);
    link.post(CLOSE).expect("the close request still posts");
    gate.open();
    for _ in 0..UI_CALL_LIMIT {
        let _ = answer(&mut link);
    }
}

#[test]
fn the_link_is_disconnected_once_the_handle_has_ended_for_the_caller() {
    // No UI VM at all: not disconnected (nothing to lose), but nothing can be posted.
    let mut empty = CodekarlUi::new(UiSlot::default());
    assert!(!empty.is_disconnected());
    assert_eq!(empty.post(UiEvent::Opened), Err(PostError::Disconnected));
    assert!(empty.take_answer().is_none());

    // A cancelled handle is Ending: disconnected, and a post says so.
    let harness = Harness::new("", Extras::default());
    let mut link = harness.ui.clone();
    assert!(!link.is_disconnected());
    harness.vm.borrow_mut().cancel();
    assert!(link.is_disconnected());
    assert_eq!(link.post(UiEvent::Opened), Err(PostError::Disconnected));
}

#[test]
fn a_terminal_failure_is_remembered_with_its_text() {
    let ran = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ran);
    let boom: HostFunction = Arc::new(move |_| {
        flag.store(true, Ordering::SeqCst);
        panic!("a host panic in a callback");
    });
    let harness = Harness::new(
        "window.on_opened(function() window.boom() end)",
        Extras {
            functions: vec![("boom", boom)],
            after_wake: None,
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    link.post(UiEvent::Opened).expect("posted");
    let give_up = Instant::now() + Duration::from_secs(10);
    while !link.is_disconnected() {
        assert!(Instant::now() < give_up, "the failure was never seen");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(ran.load(Ordering::SeqCst));
    let text = link.failure().expect("the failure text");
    assert!(text.contains("a host panic in a callback"), "{text}");
    assert!(link.is_disconnected(), "and it stays disconnected");
    assert!(
        link.take_answer().is_none(),
        "a host panic sends no call result"
    );
}

// --- the simulation's time (`game_time`)

pub(super) fn snapshot_at(hour: u8, speed: u8, paused: Option<PauseReason>) -> SimSnapshot {
    let date = ck_sim::Date {
        year: 768,
        month: 10,
        day: 9,
        hour,
    };
    SimSnapshot {
        tick: ck_sim::GameTime::from_date(date).expect("a valid date"),
        date,
        speed: ck_sim::Speed::new(speed).expect("a speed"),
        paused,
        unsaved: false,
        layers: ck_sim::MapLayers::default(),
        log_choices: ck_sim::LogChoices::default(),
        economy_revision: 0,
        history_revision: 0,
        economy: None,
        expeditions: Arc::new(Vec::new()),
        pop_trade: Arc::new(Vec::new()),
        weather: Arc::new(BTreeMap::new()),
        events: Arc::new(Vec::new()),
        events_revision: 0,
        world: 0,
    }
}

#[test]
fn ordered_layer_snapshots_reach_the_map_on_the_next_input_pass() {
    let harness = Harness::new(
        "frame.on_update(function() end)",
        Extras {
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let (controller, sink) = crate::map_app::tests::river_link_fixture();
    let map = crate::map_app::shared(controller);
    let initial_camera = crate::map_app::lock(&map).camera().unwrap();
    let slot = SimSlot::new(Arc::new(|| {}));
    let (sender, _receiver) = std::sync::mpsc::channel();
    let mut link =
        CodekarlUi::with_map(harness.ui.slot.clone(), Arc::clone(&map)).with_sim(SimLink {
            views: Arc::default(),
            controls: crate::game::controls::SimControls::new(sender),
            slot: Arc::clone(&slot),
            time_registered: Arc::new(AtomicBool::new(false)),
            hover_registered: Arc::new(AtomicBool::new(false)),
            select_registered: Arc::new(AtomicBool::new(false)),
        });
    let mut tick = known_tick();
    tick.metrics.points = (400, 320);
    tick.metrics.pixels = PixelSize {
        width: 800,
        height: 640,
    };
    tick.input.actions.clear();
    tick.input.transitions.clear();
    tick.input.overflow = false;
    let mut changed = snapshot_at(0, 1, Some(PauseReason::Load));
    changed.layers.rivers = true;
    changed.unsaved = true;
    slot.publish(changed.clone());
    link.input(&tick).unwrap();
    assert!(!sink.latest().map.unwrap().camera.rivers().is_empty());
    assert_eq!(crate::map_app::lock(&map).camera().unwrap(), initial_camera);
    let mut loaded = changed;
    loaded.layers.rivers = false;
    loaded.unsaved = false;
    loaded.world += 1;
    slot.publish(loaded);
    link.input(&tick).unwrap();
    assert!(sink.latest().map.unwrap().camera.rivers().is_empty());
    assert_eq!(crate::map_app::lock(&map).camera().unwrap(), initial_camera);
}
