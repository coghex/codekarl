//! Callback registration generation boundaries, unregister trimming, and epoch interleaving tests.

use super::*;

/// A link over a VM that records every table, with the registration the test publishes by hand (it plays the setter's observer).
fn registered_link() -> (CodekarlUi, FrameRegistration, Tables, Harness) {
    let tables: Tables = Arc::default();
    let record: HostFunction = {
        let tables = Arc::clone(&tables);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                tables
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        "frame.on_update(function(f) window.record(f) end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let registration = FrameRegistration::default();
    let link = harness.ui.clone().with_registration(registration.clone());
    (link, registration, tables, harness)
}

fn press_of(name: &str) -> InputSnapshot {
    let mut input = with(idle(), name, true, true, false);
    input.transitions = vec![edge(name, Edge::Press)];
    input
}

fn delivered(link: &mut CodekarlUi, tables: &Tables, sequence: u64) -> ConfigValue {
    link.post(update(sequence)).expect("accepted");
    let _ = answer(link);
    tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .last()
        .cloned()
        .expect("a table")
}

#[test]
fn registering_later_delivers_nothing_from_before_the_first_tick_that_saw_the_new_generation() {
    let (mut link, registration, tables, _harness) = registered_link();
    // Not registered yet: a press is not kept.
    link.input(&tick(press_of("x"))).expect("a tick");
    // The observer publishes; the next tick is the boundary. A press at that tick is delivered; the one before never is.
    registration.publish(true);
    link.input(&tick(press_of("y"))).expect("the boundary tick");
    let table = delivered(&mut link, &tables, 1);
    assert_eq!(
        transitions_of(&table),
        [("y".to_owned(), "press".to_owned())],
        "from the boundary tick on, nothing before it"
    );
}

#[test]
fn a_register_and_unregister_within_one_tick_leave_the_stash_trimmed() {
    let (mut link, registration, tables, _harness) = registered_link();
    registration.publish(true);
    link.input(&tick(press_of("x"))).expect("a registered tick");
    // Between two ticks the script registers and unregisters: one generation change, the final bit.
    registration.publish(true);
    registration.publish(false);
    link.input(&tick(press_of("y"))).expect("the next tick");
    // The stash holds nothing of either press; only the held state follows.
    let table = delivered(&mut link, &tables, 1);
    assert!(transitions_of(&table).is_empty());
    assert_eq!(flags_of(&table, "y"), (true, false, false));
}

#[test]
fn a_not_registered_answer_for_an_earlier_epoch_neither_clears_the_new_stash_nor_follows_it() {
    // A VM with no callback: the update posted earlier is answered `NotRegistered`, and that answer arrives after the registration.
    let harness = Harness::new(
        "",
        Extras {
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let registration = FrameRegistration::default();
    let mut link = harness.ui.clone().with_registration(registration.clone());
    link.input(&tick(idle())).expect("a tick");
    link.post(update(1)).expect("posted");
    registration.publish(true);
    link.input(&tick(press_of("x"))).expect("the boundary tick");
    let stale = answer(&mut link);
    assert_eq!(
        stale.answer,
        Answer::NotRegistered,
        "the earlier update found no callback"
    );
    let stash = link.state.stash.borrow();
    assert_eq!(
        stash
            .transitions()
            .map(|t| t.action.as_str())
            .collect::<Vec<_>>(),
        ["x"],
        "the answer left the new registration's stash alone (and it is not mapped to a success)"
    );
}

#[test]
fn the_controlled_interleaving_delivers_the_press_that_the_boundary_tick_stashed() {
    let (mut link, registration, tables, _harness) = registered_link();
    // 1. a tick while unregistered
    link.input(&tick(idle())).expect("step 1");
    // 2. one publish of registered = true
    registration.publish(true);
    // 3. a tick with a press: it observes the new generation, clears, then stashes the press
    link.input(&tick(press_of("x"))).expect("step 3");
    // 4. a tick with no new publish and no new input
    link.input(&tick(with(idle(), "x", true, false, false)))
        .expect("step 4");
    let table = delivered(&mut link, &tables, 1);
    assert_eq!(
        transitions_of(&table),
        [("x".to_owned(), "press".to_owned())],
        "the press is delivered by the next accepted post and was not cleared at step 4"
    );
    assert_eq!(flags_of(&table, "x"), (true, true, false));
}

/// The reviewer's ordering case, through the real setter: an old press is stashed, the script re-registers between two ticks (the
/// observer publishes the new generation and advances the control's epoch, which restarts the UI cursor at once), and the update
/// is posted before the next tick. The old press must not reach the new callback; the first press from a tick that follows must.
#[test]
fn a_re_registration_between_ticks_never_lets_an_older_press_reach_the_new_callback_in_a_post_before_the_next_tick()
 {
    use crate::frame_api::{FrameBackend, extension};
    use ck_window::UpdateSettings;

    let tables: Tables = Arc::default();
    let record: HostFunction = {
        let tables = Arc::clone(&tables);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                tables
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let control = UpdateSettings::new(60, Duration::from_millis(100))
        .expect("valid pacing")
        .control();
    let registration = FrameRegistration::default();
    let setter = extension(
        true,
        FrameBackend::Control(control.clone()),
        registration.clone(),
    );
    let harness = Harness::new(
        &format!(
            "{WINDOW}\nframe.on_update(function(f) window.record(f) end)\n\
             window.on_opened(function() frame.on_update(function(f) window.record(f) end) end)"
        ),
        Extras {
            functions: vec![("record", record)],
            extensions: vec![setter],
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone().with_registration(registration.clone());
    let (generation_before, registered) = registration.state();
    assert!(registered, "the script registered at load");

    // 1. A tick stashes an old press under the first registration.
    link.input(&tick(press_of("x"))).expect("a tick");
    // 2. The script registers again (the real setter and its observer): a new generation, and `UpdateControl::set` advances the
    // control's epoch, which restarts the UI cursor (so the update below is due at once).
    link.post(UiEvent::Opened).expect("opened is posted");
    // (`opened` returns nothing, which the link maps to `Decline`; the loop ignores it for `opened`.)
    assert_eq!(answer(&mut link).answer, Answer::Decline);
    assert_ne!(
        registration.state().0,
        generation_before,
        "a new generation"
    );
    // 3. The restarted UI cursor posts before the next tick has run.
    link.post(update(1)).expect("the update is posted");
    let _ = answer(&mut link);
    let first = tables
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .last()
        .cloned()
        .expect("a table");
    assert!(
        transitions_of(&first).is_empty(),
        "the older registration's press did not reach the new callback: {first:?}"
    );
    assert_eq!(
        flags_of(&first, "x"),
        (true, false, false),
        "only its held state remains"
    );
    // 4. From the next tick on, input is delivered.
    link.input(&tick(press_of("y"))).expect("the next tick");
    let second = delivered(&mut link, &tables, 2);
    assert_eq!(
        transitions_of(&second),
        [("y".to_owned(), "press".to_owned())]
    );
}
