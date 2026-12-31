//! Final-wake host-panic regression, UI cancellation, and close-binding tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// The UI link: disconnection (CK-62 §7.3)
// ---------------------------------------------------------------------------------------------

/// A host function that records it ran and then panics (a host panic in a callback sends no call result).
pub(super) fn panic_function(ran: &Arc<AtomicBool>) -> HostFunction {
    let ran = Arc::clone(ran);
    Arc::new(move |_| {
        ran.store(true, Ordering::SeqCst);
        panic!("a host panic in a callback");
    })
}

#[test]
fn the_final_wake_regression_a_host_panic_with_the_owner_held_after_its_wake_ends_the_loop_failed()
{
    // The UI VM's callback hits a host panic: no call result is sent, only the terminal failure report,
    // and then the report wake. The gate holds the owner thread *inside* that wake, so it never returns
    // and no further wake follows. The loop, woken by that wake, must see the failure through
    // `is_disconnected()` on its next pass instead of going back to sleep.
    let gate = Gate::new();
    let ran = Arc::new(AtomicBool::new(false));
    let hold = Arc::clone(&gate);
    let flag = Arc::clone(&ran);
    let harness = Harness::new(
        &format!("{WINDOW}\nwindow.on_opened(function() window.boom() end)"),
        Extras {
            functions: vec![("boom", panic_function(&ran))],
            after_wake: Some(Arc::new(move || {
                if flag.load(Ordering::SeqCst) {
                    hold.wait();
                }
            })),
            ..Extras::default()
        },
    );
    let latch = ResourceLatch::new();
    let started = Instant::now();
    let outcome = run_with(
        &harness,
        BackendScript {
            // A missed wake would leave the loop asleep for this long: far past the assertion below.
            wait_bound: Duration::from_secs(15),
            ..BackendScript::default()
        },
        PresenterScript::default(),
        &latch,
        DRAIN,
    );
    let took = started.elapsed();
    gate.open();
    assert!(ran.load(Ordering::SeqCst));
    let message = failed(&outcome.end);
    assert!(message.contains("the ui VM failed"), "{message}");
    assert!(message.contains("a host panic in a callback"), "{message}");
    assert!(
        took < Duration::from_secs(8),
        "the loop slept instead of seeing the failure: {took:?}"
    );
    assert!(!harness.vm.borrow().is_finished() || harness.ui.failure().is_some());
}

#[test]
fn a_ui_vm_that_was_cancelled_ends_the_loop_failed() {
    let harness = Harness::new(WINDOW, Extras::default());
    // `cancel` moves the handle to Ending at once: it has ended for the caller.
    harness.vm.borrow_mut().cancel();
    let latch = ResourceLatch::new();
    let started = Instant::now();
    let outcome = run_with(
        &harness,
        BackendScript {
            wait_bound: Duration::from_secs(15),
            ..BackendScript::default()
        },
        PresenterScript::default(),
        &latch,
        DRAIN,
    );
    assert!(
        failed(&outcome.end).contains("the ui VM ended"),
        "{:?}",
        outcome.end
    );
    assert!(started.elapsed() < Duration::from_secs(8));
    assert!(!latch.is_set());
}

// ---------------------------------------------------------------------------------------------
// The owner typing (spec r5)
// ---------------------------------------------------------------------------------------------

#[test]
fn extra_close_requests_from_a_typing_owner_are_declined_and_change_nothing() {
    // The fixture declines every close request (as every windowed fixture does) and counts them. Escape
    // presses and close-button clicks are injected into the fake backend's queue at chosen passes, as real
    // typing would be; the run still ends exactly as it does without them: by the quit, not by a close.
    let declined = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&declined);
    let decline: HostFunction = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    });
    let harness = Harness::new(
        &format!(
            "{WINDOW}\nwindow.on_close_request(function(source) window.declined() return false end)"
        ),
        Extras {
            functions: vec![("declined", decline)],
            after_wake: None,
            ..Extras::default()
        },
    );
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
    let seen = Arc::clone(&declined);
    let outcome = run_hooked(
        &harness,
        BackendScript {
            wait_bound: Duration::from_millis(20),
            ..BackendScript::default()
        },
        PresenterScript::default(),
        &latch,
        DRAIN,
        |backend| {
            let queue = Arc::clone(&backend.pending);
            backend.on_pump = Some(Box::new(move |pass| {
                let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
                match pass {
                    2 | 80 => queue.extend([
                        NativeEvent::Key {
                            key: ck_window::Key::Escape,
                            down: true,
                            repeat: false,
                        },
                        NativeEvent::Key {
                            key: ck_window::Key::Escape,
                            down: false,
                            repeat: false,
                        },
                    ]),
                    // A burst: only one request is ever outstanding, the rest are absorbed.
                    40 => queue.extend([NativeEvent::CloseButton; 3]),
                    _ => {}
                }
                drop(queue);
                if seen.load(Ordering::SeqCst) >= 3 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    assert_eq!(outcome.end, RunEnd::Quit, "{:?}", outcome.events);
    assert!(
        declined.load(Ordering::SeqCst) >= 3,
        "{}",
        declined.load(Ordering::SeqCst)
    );
    assert!(!latch.is_set());
    assert!(outcome.events.iter().any(|event| event == "destroy_window"));
    assert!(!harness.notes.unproven.get());
}

#[test]
fn the_configured_close_binding_replaces_escape_in_the_native_loop() {
    // The configuration's `[input.bindings]` reach the loop's mapper: with `close = ["KeyQ"]` a normalised Escape
    // requests nothing and a normalised Q requests a close; with the defaults Escape is the close binding (it is no
    // longer a hardcoded path of the loop) and Q requests nothing. The fixture declines every request it gets.
    for (bindings, escape_closes) in [
        (
            ck_window::Bindings::from_entries([("close".to_owned(), vec!["KeyQ".to_owned()])])
                .expect("valid"),
            false,
        ),
        (
            ck_window::Bindings::from_entries(std::iter::empty()).expect("the defaults"),
            true,
        ),
    ] {
        let declined = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&declined);
        let decline: HostFunction = Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        });
        let harness = Harness::new(
            &format!(
                "{WINDOW}\nwindow.on_close_request(function(source) window.declined() return false end)"
            ),
            Extras {
                functions: vec![("declined", decline)],
                after_wake: None,
                ..Extras::default()
            },
        );
        let latch = ResourceLatch::new();
        let quit = Arc::clone(&harness.quit);
        let seen = Arc::clone(&declined);
        // How many requests the fixture had declined when Q went in.
        let before_q = Arc::new(AtomicUsize::new(usize::MAX));
        let recorded = Arc::clone(&before_q);
        let mut env = harness.env();
        env.settings = env.settings.clone().with_bindings(bindings);
        let key = |key, down| NativeEvent::Key {
            key,
            down,
            repeat: false,
        };
        let outcome = run_hooked_in(
            &env,
            &harness,
            BackendScript {
                wait_bound: Duration::from_millis(20),
                ..BackendScript::default()
            },
            PresenterScript::default(),
            &latch,
            DRAIN,
            |backend| {
                let queue = Arc::clone(&backend.pending);
                let started = Cell::new(None::<Instant>);
                backend.on_pump = Some(Box::new(move |pass| {
                    let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
                    if pass == 2 {
                        queue.extend([
                            key(ck_window::Key::Escape, true),
                            key(ck_window::Key::Escape, false),
                        ]);
                        started.set(Some(Instant::now()));
                    }
                    // Q goes in once Escape's request was declined (when Escape is bound), or after a good wait
                    // that shows Escape requested nothing.
                    if let Some(at) = started.get()
                        && recorded.load(Ordering::SeqCst) == usize::MAX
                        && (seen.load(Ordering::SeqCst) >= 1
                            || at.elapsed() > Duration::from_millis(400))
                    {
                        recorded.store(seen.load(Ordering::SeqCst), Ordering::SeqCst);
                        queue.push_back(key(ck_window::Key::KeyQ, true));
                    }
                    drop(queue);
                    let done = recorded.load(Ordering::SeqCst) != usize::MAX
                        && (!escape_closes && seen.load(Ordering::SeqCst) >= 1
                            || escape_closes
                                && started
                                    .get()
                                    .is_some_and(|at| at.elapsed() > Duration::from_millis(900)));
                    if done || pass > 4000 {
                        quit.store(true, Ordering::SeqCst);
                    }
                }));
            },
        );
        assert_eq!(outcome.end, RunEnd::Quit, "{:?}", outcome.events);
        assert_eq!(
            before_q.load(Ordering::SeqCst),
            usize::from(escape_closes),
            "Escape requests a close exactly when it is bound to close"
        );
        assert_eq!(
            declined.load(Ordering::SeqCst),
            1,
            "and in either case exactly one request in all: Q closes only when it is bound, and then Escape did not"
        );
        assert!(!latch.is_set());
    }
}

// --- the paced UI update (`frame_update`), over the real loop and a real UI VM
