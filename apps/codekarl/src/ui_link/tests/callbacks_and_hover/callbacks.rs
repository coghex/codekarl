//! Close-request results, failed callbacks, posted event calls, and step-marker tests.

use super::*;

#[test]
fn a_close_request_result_is_accepted_only_by_a_first_value_of_true() {
    for (values, wanted) in [
        (vec![Some(ConfigValue::Bool(true))], Answer::Accept),
        (vec![Some(ConfigValue::Bool(false))], Answer::Decline),
        (vec![], Answer::Decline),
        (vec![None], Answer::Decline),
        (
            vec![Some(ConfigValue::String("true".to_owned()))],
            Answer::Decline,
        ),
        (vec![Some(ConfigValue::Integer(1))], Answer::Decline),
        (
            vec![
                Some(ConfigValue::Bool(false)),
                Some(ConfigValue::Bool(true)),
            ],
            Answer::Decline,
        ),
    ] {
        assert_eq!(
            answer_of(&CLOSE, returned(values.clone())),
            wanted,
            "{values:?}"
        );
    }
    assert_eq!(
        answer_of(&CLOSE, CallOutcome::NotRegistered),
        Answer::NotRegistered
    );
    // `opened` maps the same way (the loop ignores Accept and Decline there).
    assert_eq!(
        answer_of(
            &UiEvent::Opened,
            returned(vec![Some(ConfigValue::Bool(true))])
        ),
        Answer::Accept
    );
    assert_eq!(
        answer_of(&UiEvent::Opened, CallOutcome::NotRegistered),
        Answer::NotRegistered
    );
}

#[test]
fn a_failed_callback_keeps_its_name_message_and_traceback() {
    let failed = |event: &UiEvent| {
        answer_of(
            event,
            CallOutcome::Failed {
                message: "main.lua:3: boom".to_owned(),
                traceback: "stack traceback:\n\t[C]: in ?".to_owned(),
            },
        )
    };
    assert_eq!(
        failed(&CLOSE),
        Answer::Failed {
            message:
                "ui callback close_request failed: main.lua:3: boom\nstack traceback:\n\t[C]: in ?"
                    .to_owned()
        }
    );
    assert_eq!(
        failed(&UiEvent::Opened),
        Answer::Failed {
            message: "ui callback opened failed: main.lua:3: boom\nstack traceback:\n\t[C]: in ?"
                .to_owned()
        }
    );
}

#[test]
fn every_event_is_a_posted_call_with_its_arguments() {
    let none = InputStash::default();
    assert_eq!(call_of(&UiEvent::Opened, &none), Ok(("opened", Vec::new())));
    for (source, text) in [(CloseSource::Button, "button"), (CloseSource::Key, "key")] {
        assert_eq!(
            call_of(&UiEvent::CloseRequested { source }, &none),
            Ok(("close_request", vec![ConfigValue::String(text.to_owned())]))
        );
    }
}

#[test]
fn a_real_vm_accepts_declines_and_defaults_through_the_link() {
    let harness = Harness::new(
        "window.on_close_request(function(source) return source == 'key' end)\n\
         window.on_opened(function() error('opened failed') end)",
        Extras::default(),
    );
    let mut link = harness.ui.clone();
    let button = UiEvent::CloseRequested {
        source: CloseSource::Button,
    };
    let key = UiEvent::CloseRequested {
        source: CloseSource::Key,
    };
    for (event, wanted) in [(button, Answer::Decline), (key, Answer::Accept)] {
        link.post(event.clone()).expect("posted");
        let got = answer(&mut link);
        assert_eq!((got.event, got.answer), (event, wanted));
    }
    link.post(UiEvent::Opened).expect("posted");
    let got = answer(&mut link);
    assert_eq!(got.event, UiEvent::Opened);
    let Answer::Failed { message } = got.answer else {
        panic!("opened should have failed");
    };
    assert!(
        message.starts_with("ui callback opened failed: "),
        "{message}"
    );
    assert!(message.contains("opened failed"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert_eq!(link.outstanding(), 0);
    assert!(
        !link.is_disconnected(),
        "a failed callback leaves the VM serving"
    );
}

#[test]
fn a_close_callback_step_marker_is_emitted_only_on_the_following_update() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            if let Some(Some(ConfigValue::String(value))) = arguments.first() {
                seen.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    let harness = Harness::new(
        "local close_pending = false\n\
         window.on_close_request(function()\n\
           window.record('close-callback')\n\
           close_pending = true\n\
           return false\n\
         end)\n\
         frame.on_update(function()\n\
           if close_pending then\n\
             window.record('step-marker')\n\
             close_pending = false\n\
           end\n\
         end)",
        Extras {
            functions: vec![("record", record)],
            extensions: vec![frame_extension()],
            ..Extras::default()
        },
    );
    let mut link = harness.ui.clone();
    let close = UiEvent::CloseRequested {
        source: CloseSource::Key,
    };
    link.post(close.clone()).expect("close request posted");
    let closed = answer(&mut link);
    assert_eq!((closed.event, closed.answer), (close, Answer::Decline));
    assert_eq!(
        &*seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &["close-callback"],
        "the close callback returned without emitting the driver's next-step marker"
    );

    let update = update(1);
    link.post(update.clone()).expect("following update posted");
    let updated = answer(&mut link);
    assert_eq!((updated.event, updated.answer), (update, Answer::Returned));
    assert_eq!(
        &*seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
        &["close-callback", "step-marker"],
        "the marker is emitted only when the next frame update runs"
    );
}

#[test]
fn no_callback_registered_is_the_default_answer() {
    let harness = Harness::new("", Extras::default());
    let mut link = harness.ui.clone();
    link.post(CLOSE).expect("posted");
    assert_eq!(answer(&mut link).answer, Answer::NotRegistered);
}
