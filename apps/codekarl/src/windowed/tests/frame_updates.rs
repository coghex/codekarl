//! Native-loop `frame_update` input snapshots, error handling, and off-state tests.

use super::*;

/// A run environment whose loop has the configured bindings and the `[frame]` update source, **off**, with the handle
/// that turns it on (milestone 5-8's `frame.on_update` will).
pub(super) fn updating_env(
    harness: &Harness,
    config_text: &str,
) -> (RunEnv, ck_window::UpdateControl) {
    let config = crate::config::load_text_for_test(config_text);
    let updates = config.frame.update_settings().expect("valid pacing");
    let control = updates.control();
    let mut env = harness.env();
    env.settings = env
        .settings
        .clone()
        .with_bindings(config.bindings.clone())
        .with_updates(updates);
    (env, control)
}

/// A host function `window.record(value)` that collects what a script passes it.
fn recorder_function() -> (
    HostFunction,
    Arc<std::sync::Mutex<Vec<ck_lua::ConfigValue>>>,
) {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let function: HostFunction = {
        let seen = Arc::clone(&seen);
        Arc::new(move |arguments| {
            if let Some(Some(value)) = arguments.first() {
                seen.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(value.clone());
            }
            Ok(Vec::new())
        })
    };
    (function, seen)
}

fn float(value: f64) -> ck_lua::ConfigValue {
    ck_lua::ConfigValue::Float(value)
}

fn flags(held: bool, pressed: bool, released: bool) -> ck_lua::ConfigValue {
    ck_lua::ConfigValue::Table(
        [("held", held), ("pressed", pressed), ("released", released)]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), ck_lua::ConfigValue::Bool(value)))
            .collect(),
    )
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one run, then the table it produced checked key by key"
)]
fn the_native_loop_posts_the_frame_update_table_of_a_real_input_snapshot() {
    // Keys go in, then the update source is switched on: the first update carries a held action, a tapped one, an
    // unbound one (false) and the transitions in order, for the window the fake backend opened (100 x 80 points, twice
    // that in pixels).
    let (record, seen) = recorder_function();
    let harness = Harness::new(
        &format!("{WINDOW}\nframe.on_update(function(f) window.record(f) end)"),
        Extras {
            functions: vec![("record", record)],
            extensions: vec![crate::testing::frame_extension()],
            ..Extras::default()
        },
    );
    let (env, control) = updating_env(&harness, "[input.bindings]\nmove_up = []\n");
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
    let key = |key, down| NativeEvent::Key {
        key,
        down,
        repeat: false,
    };
    let looked = Arc::clone(&seen);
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
            backend.on_pump = Some(Box::new(move |pass| {
                if pass == 2 {
                    queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .extend([
                            key(ck_window::Key::KeyA, true),
                            key(ck_window::Key::KeyR, true),
                            key(ck_window::Key::KeyR, false),
                        ]);
                }
                if pass == 8 {
                    control.set(true);
                }
                let got = looked.lock().unwrap_or_else(PoisonError::into_inner).len();
                if got >= 2 || pass > 4000 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    assert_eq!(outcome.end, RunEnd::Quit, "{:?}", outcome.events);
    let seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
    assert!(seen.len() >= 2, "two updates reached the script: {seen:?}");
    let ck_lua::ConfigValue::Table(first) = &seen[0] else {
        panic!("a table: {:?}", seen[0]);
    };
    assert_eq!(first["sequence"], ck_lua::ConfigValue::Integer(1));
    assert_eq!(
        first["dt"],
        float(0.0),
        "no time has passed before the first"
    );
    assert_eq!(first["elapsed"], float(0.0));
    for (key, value) in [
        ("width", 100),
        ("height", 80),
        ("pixel_width", 200),
        ("pixel_height", 160),
    ] {
        assert_eq!(first[key], ck_lua::ConfigValue::Integer(value), "{key}");
    }
    let ck_lua::ConfigValue::Table(actions) = &first["actions"] else {
        panic!("actions: {:?}", first["actions"]);
    };
    assert_eq!(
        actions["move_left"],
        flags(true, true, false),
        "held and pressed"
    );
    assert_eq!(
        actions["reload_texture"],
        flags(false, true, true),
        "tapped"
    );
    assert_eq!(
        actions["move_up"],
        flags(false, false, false),
        "unbound, present and false"
    );
    assert_eq!(
        actions["close"],
        flags(false, false, false),
        "an action nothing touched"
    );
    let edge = |action: &str, kind: &str| {
        ck_lua::ConfigValue::Table(
            [("action", action), ("kind", kind)]
                .into_iter()
                .map(|(name, value)| {
                    (
                        name.to_owned(),
                        ck_lua::ConfigValue::String(value.to_owned()),
                    )
                })
                .collect(),
        )
    };
    assert_eq!(
        first["transitions"],
        ck_lua::ConfigValue::Array(vec![
            edge("move_left", "press"),
            edge("reload_texture", "press"),
            edge("reload_texture", "release"),
        ]),
        "the transitions in order"
    );
    assert_eq!(first["overflow"], ck_lua::ConfigValue::Bool(false));
    assert_eq!(first["reset"], ck_lua::ConfigValue::Bool(false));
    // The second update: later, and the edges were acknowledged by the first (the held action stays held).
    let ck_lua::ConfigValue::Table(second) = &seen[1] else {
        panic!("a table: {:?}", seen[1]);
    };
    assert_eq!(second["sequence"], ck_lua::ConfigValue::Integer(2));
    let ck_lua::ConfigValue::Table(later) = &second["actions"] else {
        panic!("actions: {:?}", second["actions"]);
    };
    assert_eq!(later["move_left"], flags(true, false, false));
    assert_eq!(later["reload_texture"], flags(false, false, false));
}

#[test]
fn a_raising_frame_update_ends_the_run_failed_and_is_not_retried() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let count: HostFunction = Arc::new(move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Vec::new())
    });
    let harness = Harness::new(
        &format!("{WINDOW}\nframe.on_update(function(f) window.count() error('update boom') end)"),
        Extras {
            functions: vec![("count", count)],
            extensions: vec![crate::testing::frame_extension()],
            ..Extras::default()
        },
    );
    let (env, control) = updating_env(&harness, "");
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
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
            backend.on_pump = Some(Box::new(move |pass| {
                if pass == 4 {
                    control.set(true);
                }
                if pass > 4000 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    let message = failed(&outcome.end);
    assert!(
        message.starts_with("ui callback frame_update failed: "),
        "{message}"
    );
    assert!(message.contains("update boom"), "{message}");
    assert!(message.contains("stack traceback"), "{message}");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "a callback with side effects is not retried"
    );
}

/// The final-publication rule end to end (design §11.1, CK-109): a frame callback that moves a quad and then raises still
/// publishes the move (the completion hook runs on failure too), and the run ends failed (status 1, as for any raising
/// callback). Negative control: a hook that skipped failed callbacks would leave one publication, not two.
#[test]
fn a_frame_callback_that_moves_a_quad_then_raises_publishes_the_move_and_ends_the_run_failed() {
    use ck_resources::{Assets, Mode, ResourceLimits, ResourceService, ServiceWakes};

    let assets = crate::testing::Dir::new();
    std::fs::write(
        assets.0.join("a.png"),
        crate::testing::png(8, 4, &[200; 8 * 4 * 4]),
    )
    .expect("an image");
    let service = ResourceService::with_assets(
        ResourceLimits::DEFAULT,
        Mode::Backend,
        ServiceWakes {
            jobs: None,
            uploads: None,
            retirements: None,
        },
        Some(Assets::new(assets.0.clone())),
    )
    .expect("a service");
    let harness = Harness::new(
        &format!(
            "{WINDOW}\nlocal t = texture.load('a.png')\nlocal q\n\
             function startup() q = render.create_quad{{texture = t, x = 1, y = 1, width = 5, height = 5}} end\n\
             frame.on_update(function(f) render.set_position(q, 50, 60) error('update boom') end)"
        ),
        Extras {
            assets: Some(assets.0.clone()),
            service: Some(service),
            extensions: vec![crate::testing::frame_extension()],
            ..Extras::default()
        },
    );
    assert_eq!(
        harness.bridge.counts().published,
        1,
        "startup published the created quad"
    );
    let (env, control) = updating_env(&harness, "");
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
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
            backend.on_pump = Some(Box::new(move |pass| {
                if pass == 4 {
                    control.set(true);
                }
                if pass > 4000 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    let message = failed(&outcome.end);
    assert!(message.contains("update boom"), "{message}");
    assert_eq!(
        harness.bridge.counts().published,
        2,
        "the move was published although the callback raised: {:?}",
        outcome.events
    );
}

#[test]
fn nothing_is_posted_while_the_update_source_is_off() {
    // The update source is configured (the native path's default) and a script has registered `frame_update`, but the
    // control was never turned on: no update is posted and the run is as it was.
    let (record, seen) = recorder_function();
    let harness = Harness::new(
        &format!("{WINDOW}\nframe.on_update(function(f) window.record(f) end)"),
        Extras {
            functions: vec![("record", record)],
            extensions: vec![crate::testing::frame_extension()],
            ..Extras::default()
        },
    );
    let (env, _control) = updating_env(&harness, "");
    let latch = ResourceLatch::new();
    let quit = Arc::clone(&harness.quit);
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
            backend.on_pump = Some(Box::new(move |pass| {
                if pass > 60 {
                    quit.store(true, Ordering::SeqCst);
                }
            }));
        },
    );
    assert_eq!(outcome.end, RunEnd::Quit, "{:?}", outcome.events);
    assert!(
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "the control is off: no update reached the script"
    );
}
