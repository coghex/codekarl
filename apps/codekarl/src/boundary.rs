//! The failure boundary (design §7, §10), end to end: this test executable re-executes itself as a **child**
//! that runs the executable's own `execute_with` (the very code `main` runs) with a fake backend and a fake
//! presenter, through the real logger, the real panic hook and the real exit path. The parent checks only
//! what a process shows from outside: its exit status, its output and the marker files it left.
//!
//! Nothing here is in the production binary: the fakes live in this test build, and the child is started
//! by the parent with an environment variable that only this test reads.
//!
//! Every child is supervised by `tests/supervisor` (shared with the real-window tests): a whole-process
//! deadline, a bounded kill and reap on every path (also when the parent panics), readers whose errors fail
//! the case, and a failure to inspect fails closed. The supervisor's own failure paths are tested at the end
//! of this file.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;

use ck_render_2d::Renderer;
use ck_window::Notifier;

use crate::cli::RunOptions;
use crate::fakes::{
    BackendScript, End, FakeBackend, FakeGpu, FakePresenter, PresenterScript, Recorder,
};
use crate::windowed::{self, Plan, RunClosure, Setup};
use crate::{Shared, execute_with, lifecycle, mode};

#[path = "../tests/supervisor/mod.rs"]
pub(crate) mod supervisor;
use supervisor::{Seen, Supervised};

mod failure_paths;
mod readers;
mod split_readers;
mod supervision;

/// The case the child runs; absent in the parent and in an ordinary `cargo test`.
const CASE: &str = "CK_BOUNDARY_CASE";
/// The directory with the child's configuration, scripts and marker files.
const DIR: &str = "CK_BOUNDARY_DIR";
/// The longest a child may run.
const DEADLINE: Duration = Duration::from_secs(60);

/// What a case does to the fakes and the scripts.
#[expect(
    clippy::struct_excessive_bools,
    reason = "a bag of independent case switches, each documented, is the point of this type"
)]
struct Case {
    backend: BackendScript,
    presenter: PresenterScript,
    /// The UI script's body after `window.open`.
    ui: String,
    /// The teardown deadline the loop gets.
    teardown: Duration,
    /// How the fake backend drives a held callback (the late-failure cases).
    held: Option<Held>,
    /// The fake backend's pump with this index sets the quit flag, as the signal thread does.
    quit_at_pump: Option<u32>,
    /// Which renderer wraps the presenter (CK-93): none, or a Metal-shaped backend. (The Vulkan path's own
    /// renderer is tested in `vulkan::tests`, over its fake stack.)
    render: Render,
    /// The log level of the case's configuration is `debug` (so the end-of-run counts are in the output).
    debug: bool,
    /// The UI VM's `shutdown()` also calls `render.quad` (the bridge has ended by then, so it is discarded).
    shutdown_quad: bool,
    /// The run is headless (`--headless`): no backend, no renderer.
    headless: bool,
    /// The UI script does not call `window.open` at all.
    no_open: bool,
    /// The fake backend sets the quit flag as the window is created, before the presenter starts.
    quit_in_make: bool,
}

/// How a case's presenter is wrapped.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Render {
    /// Not at all: the presenter is `ck-window`'s, as in the other cases.
    Plain,
    /// A [`Renderer`] over a Metal-shaped fake: it draws what it is given.
    Shaped,
}

/// The late-failure cases: the UI's `on_opened` touches `started`, then waits for `gate`.
#[derive(Clone, Copy)]
struct Held {
    /// The gate file is created this long after the window was destroyed.
    release_after: Duration,
    /// An Escape press is delivered to the loop once the callback is held, and the callback waits for
    /// the pass that posted it (the `go` file) before it closes the window.
    escape: bool,
}

/// The Lua helpers of the fixtures: `touch(path)` leaves a marker file, `wait_for(path)` polls for one
/// (failing the script after 20 s of CPU time, so a bug ends the case instead of hanging it).
const LUA_HELPERS: &str = r"
local function touch(path)
  local file = assert(io.open(path, 'w'))
  file:write('x')
  file:close()
end
local function wait_for(path)
  local started = os.clock()
  while true do
    local file = io.open(path, 'r')
    if file then
      file:close()
      return
    end
    if os.clock() - started > 20 then
      error('timed out waiting for ' .. path)
    end
  end
end
";

/// A Lua long string for `path`.
fn lua_path(path: &Path) -> String {
    format!("[==[{}]==]", path.display())
}

/// The UI body of the late-failure cases: `on_opened` is held until the gate file exists, then raises.
/// With `escape`, it first waits for the `go` file (created by the fake backend one pump after it queued an
/// Escape, so the resulting close request is posted behind this held callback), then closes the window.
fn held_body(dir: &Path, escape: bool) -> String {
    let wait_go = if escape {
        format!(
            "wait_for({})\n  window.close()\n  ",
            lua_path(&dir.join("go"))
        )
    } else {
        String::new()
    };
    format!(
        "{LUA_HELPERS}\nwindow.on_opened(function()\n  touch({})\n  {wait_go}wait_for({})\n  error('late callback failure')\nend)",
        lua_path(&dir.join("started")),
        lua_path(&dir.join("gate")),
    )
}

/// The UI body of the render cases: a quad from the assets directory, then a close.
const RENDER_UI: &str =
    "render.quad{image='small.png', x=2, y=3}\nwindow.on_opened(function() window.close() end)";

/// The case called `name`.
fn case(name: &str, dir: &Path) -> Case {
    let close = "window.on_opened(function() window.close() end)".to_owned();
    let base = Case {
        backend: BackendScript::default(),
        presenter: PresenterScript::default(),
        ui: close,
        teardown: Duration::from_millis(400),
        held: None,
        quit_at_pump: None,
        render: Render::Plain,
        debug: false,
        shutdown_quad: false,
        headless: false,
        no_open: false,
        quit_in_make: false,
    };
    match name {
        "proven_close" => base,
        "main_panic" => Case {
            backend: BackendScript {
                panic_in_pump: true,
                ..BackendScript::default()
            },
            ui: String::new(),
            ..base
        },
        "setup_proven" => Case {
            presenter: PresenterScript {
                start_error: Some("no Metal device".to_owned()),
                ..PresenterScript::default()
            },
            ui: String::new(),
            ..base
        },
        "setup_unproven" => Case {
            presenter: PresenterScript {
                first_frame: false,
                fail: Some("the GPU setup failed".to_owned()),
                end: End::Unproven("the render thread did not send a cleanup result".to_owned()),
                ..PresenterScript::default()
            },
            ui: String::new(),
            ..base
        },
        "thread_no_result" => Case {
            presenter: PresenterScript {
                end: End::Never,
                ..PresenterScript::default()
            },
            ..base
        },
        "thread_failed_result" => Case {
            presenter: PresenterScript {
                end: End::Unproven("the render thread reported a failed cleanup".to_owned()),
                ..PresenterScript::default()
            },
            ..base
        },
        "unproven_loop_end" => Case {
            presenter: PresenterScript {
                end: End::Unproven("an unproven GPU wait".to_owned()),
                ..PresenterScript::default()
            },
            ..base
        },
        "owner_panic" => Case {
            ui: "window.on_opened(function() window.boom() end)".to_owned(),
            ..base
        },
        "other_thread_panic" => Case {
            presenter: PresenterScript {
                panic_on_other_thread: true,
                ..PresenterScript::default()
            },
            ui: String::new(),
            ..base
        },
        // A presenter failure ends the run while `on_opened` is held; the callback then fails late, within
        // the drain (the gate opens 100 ms after the window is destroyed).
        "late_after_primary_in_drain" => late_after_primary(dir, Duration::from_millis(100), base),
        // ... and in the stop phase (the gate opens 1.5 s after, past the 1 s drain).
        "late_after_primary_in_stop" => late_after_primary(dir, Duration::from_millis(1500), base),
        // Escape queued behind the held `on_opened`: its close request waits behind the callback.
        "escape_behind_held_callback" => Case {
            ui: held_body(dir, true),
            held: Some(Held {
                release_after: Duration::from_millis(1500),
                escape: true,
            }),
            ..base
        },
        // Two callbacks fail late: the held `opened`, and the `close_request` queued behind it.
        "two_late_failures" => Case {
            ui: format!(
                "{}\nwindow.on_close_request(function(source) error('close callback failure') end)",
                held_body(dir, true)
            ),
            held: Some(Held {
                release_after: Duration::from_millis(1500),
                escape: true,
            }),
            ..base
        },
        other => late_presenter_case(other, base)
            .unwrap_or_else(|| panic!("no such boundary case: {other}")),
    }
}

/// The late presenter failure cases (CK-73): the presenter publishes failures while it stops.
fn late_presenter_case(name: &str, base: Case) -> Option<Case> {
    Some(match name {
        // The presenter publishes a failure while it stops, then proves its cleanup: after a UI close ...
        "late_failure_after_close" => late_failure(&["late GPU error"], base),
        // ... after a quit (the window stays open until the pump sets the flag) ...
        "late_failure_after_quit" => Case {
            quit_at_pump: Some(2),
            ui: String::new(),
            ..late_failure(&["late GPU error"], base)
        },
        // ... two of them ...
        "two_late_failures_in_presenter" => {
            late_failure(&["first late GPU error", "second late GPU error"], base)
        }
        // ... next to a presenter failure that ended the run already ...
        "late_failure_after_primary_presenter_failure" => Case {
            presenter: PresenterScript {
                fail: Some("primary presenter failure".to_owned()),
                fail_at_stop: vec!["late GPU error".to_owned()],
                ..PresenterScript::default()
            },
            ui: String::new(),
            ..base
        },
        // ... next to a UI VM failure ...
        "late_failure_after_ui_failure" => Case {
            ui: "window.on_opened(function() window.boom() end)".to_owned(),
            ..late_failure(&["late GPU error"], base)
        },
        // ... and with an unproven cleanup, where the exit status is 3 and nothing is released.
        "late_failure_with_unproven_cleanup" => Case {
            presenter: PresenterScript {
                fail_at_stop: vec!["late GPU error".to_owned()],
                end: End::Unproven("an unproven GPU wait".to_owned()),
                ..PresenterScript::default()
            },
            ..base
        },
        _ => return render_case(name, base),
    })
}

/// The render cases (CK-93): the same script, a quad placed before the window opens, over the two renderers; and
/// the paths that end a run, each with a `render.quad` in the UI VM's `shutdown()` that must be discarded.
fn render_case(name: &str, base: Case) -> Option<Case> {
    let render = match name {
        "render_shaped" => Render::Shaped,
        _ => return shutdown_quad_case(name, base),
    };
    Some(Case {
        ui: RENDER_UI.to_owned(),
        render,
        debug: true,
        ..base
    })
}

/// A run that ends by `name`'s path, whose UI `shutdown()` calls `render.quad`: the bridge was ended by the
/// application when the run phase ended, so the write is discarded and counted (CK-93 r2).
fn shutdown_quad_case(name: &str, base: Case) -> Option<Case> {
    let case = Case {
        debug: true,
        shutdown_quad: true,
        render: Render::Shaped,
        ..base
    };
    Some(match name {
        "shutdown_quad_normal_close" => case,
        "shutdown_quad_headless" => Case {
            headless: true,
            ui: String::new(),
            ..case
        },
        "shutdown_quad_no_window" => Case {
            no_open: true,
            ui: String::new(),
            ..case
        },
        "shutdown_quad_open_and_close_in_the_first_batch" => Case {
            ui: "window.close()".to_owned(),
            ..case
        },
        "shutdown_quad_quit_before_the_presenter_starts" => Case {
            quit_in_make: true,
            ui: String::new(),
            ..case
        },
        "shutdown_quad_failed_native_creation" => Case {
            backend: BackendScript {
                create_error: Some("no window could be created".to_owned()),
                ..BackendScript::default()
            },
            ui: String::new(),
            ..case
        },
        _ => return None,
    })
}

/// A presenter that publishes these failures while it stops and then proves its cleanup.
fn late_failure(messages: &[&str], base: Case) -> Case {
    Case {
        presenter: PresenterScript {
            fail_at_stop: messages
                .iter()
                .map(|message| (*message).to_owned())
                .collect(),
            ..PresenterScript::default()
        },
        ..base
    }
}

/// A non-callback failure (the presenter's) while the UI's callback is held, and a late callback failure.
fn late_after_primary(dir: &Path, release_after: Duration, base: Case) -> Case {
    Case {
        presenter: PresenterScript {
            fail: Some("primary presenter failure".to_owned()),
            fail_when_file: Some(dir.join("started")),
            ..PresenterScript::default()
        },
        ui: held_body(dir, false),
        held: Some(Held {
            release_after,
            escape: false,
        }),
        ..base
    }
}

/// A recorder that leaves one empty file per event in `dir`.
fn marker_recorder(dir: &Path) -> Recorder {
    let dir = dir.to_path_buf();
    Arc::new(move |event| {
        let _ = fs::write(dir.join(format!("rec-{}", event.replace(' ', "_"))), "x");
    })
}

/// The Lua helper that leaves a marker file.
fn touch(path: &Path) -> String {
    format!(
        "local f = assert(io.open([==[{}]==], 'w')); f:write('x'); f:close()",
        path.display()
    )
}

/// Writes the configuration and the two scripts of a case into `dir`.
fn write_fixture(dir: &Path, case: &Case) -> PathBuf {
    let open = if case.no_open {
        ""
    } else {
        "window.open{title='boundary', width=100, height=80, clear={0, 0, 0}}\n"
    };
    let late_quad = if case.shutdown_quad {
        "render.quad{image='small.png'}"
    } else {
        ""
    };
    let ui = format!(
        "{open}\
         window.on_close_request(function(source)\n  log.info('declined close request from ' .. tostring(source))\n  return false\nend)\n\
         {}\n\
         function shutdown() {} {late_quad} end\n",
        case.ui,
        touch(&dir.join("ui_shutdown"))
    );
    let gameplay = format!(
        "function shutdown() {} end\n",
        touch(&dir.join("gameplay_shutdown"))
    );
    fs::write(dir.join("ui.lua"), ui).expect("the ui script");
    fs::write(dir.join("gameplay.lua"), gameplay).expect("the gameplay script");
    let level = if case.debug {
        "level = \"debug\"\n"
    } else {
        ""
    };
    let config = format!(
        "[log]\n{level}timestamps = false\ncolour = \"never\"\n\n[window]\nbackend = \"native-metal\"\n\n\
         [render]\nfilter = \"linear\"\nassets = '{0}/assets'\n\n\
         [lua.gameplay]\nentry = '{0}/gameplay.lua'\n\n[lua.ui]\nentry = '{0}/ui.lua'\n",
        dir.display()
    );
    fs::create_dir_all(dir.join("assets")).expect("an assets directory");
    fs::write(
        dir.join("assets/small.png"),
        crate::testing::png(8, 4, &[255; 8 * 4 * 4]),
    )
    .expect("an image");
    let path = dir.join("config.toml");
    fs::write(&path, config).expect("the configuration");
    path
}

/// The child's `main`: the real logger, panic hook and exit path around the real `execute_with`. It
/// never returns.
fn child_main(name: &str, dir: &Path) -> ! {
    let case = case(name, dir);
    let config = write_fixture(dir, &case);
    lifecycle::install_logger().expect("the logger");
    lifecycle::install_panic_hook();
    let options = RunOptions {
        export_ore_claims: None,
        config: Some(config),
        headless: case.headless,
        backend: None,
        load: None,
        seed: None,
        save: None,
    };
    let shared = Shared {
        quit: Arc::new(AtomicBool::new(false)),
        notifier: Notifier::new(),
    };
    let (quit, quit_notifier) = (Arc::clone(&shared.quit), Arc::clone(&shared.notifier));
    let record = marker_recorder(dir);
    let plan = move |setup: Setup| -> Plan {
        let mut env = setup.env;
        env.settings =
            ck_window::LoopSettings::new(64, 16, case.teardown, Duration::from_millis(100))
                .expect("settings");
        let boom: ck_lua::HostFunction = Arc::new(|_| panic!("a forced panic in the VM owner"));
        let extension = setup.extension.function("boom", boom);
        let notifier = Arc::clone(&env.notifier);
        let (backend_script, presenter_script, held) = (case.backend, case.presenter, case.held);
        let render = case.render;
        let quit_in_make = case.quit_in_make;
        let make_quit = (Arc::clone(&quit), Arc::clone(&quit_notifier));
        let quit_at_pump = case.quit_at_pump;
        let dir = dir.to_path_buf();
        let run: RunClosure = Box::new(move |_| {
            let backend_record = Arc::clone(&record);
            let presenter =
                FakePresenter::new(Arc::clone(&notifier), presenter_script, Arc::clone(&record));
            let make = move || {
                let mut backend = FakeBackend::new(backend_script, backend_record);
                if let Some(held) = held {
                    drive_held_callback(&mut backend, &dir, held);
                }
                if quit_in_make {
                    // The quit arrives as the window is being created, before the presenter starts.
                    make_quit.0.store(true, std::sync::atomic::Ordering::SeqCst);
                    make_quit.1.wake();
                }
                if let Some(index) = quit_at_pump {
                    backend.on_pump = Some(Box::new(move |pump| {
                        if pump == index {
                            quit.store(true, std::sync::atomic::Ordering::SeqCst);
                            quit_notifier.wake();
                        }
                    }));
                }
                Ok(backend)
            };
            let bridge = Arc::clone(&env.bridge);
            match render {
                Render::Plain => windowed::run_window(
                    &env,
                    make,
                    presenter,
                    &lifecycle::RESOURCES,
                    windowed::DRAIN,
                ),
                Render::Shaped => windowed::run_window(
                    &env,
                    make,
                    Renderer::new(FakeGpu::recording(Arc::clone(&record)), bridge),
                    &lifecycle::RESOURCES,
                    windowed::DRAIN,
                ),
            }
        });
        Plan {
            extension,
            run: Some(run),
            screen: None,
        }
    };
    let status = execute_with(&options, shared, &[mode::Backend::NativeMetal], plan);
    let code = lifecycle::finish_code(status);
    std::process::exit(i32::from(code));
}

/// Wires the fake backend of a late-failure case: the gate file appears `release_after` the window's
/// destruction, and with `escape` an Escape press is queued once the callback is held and the `go` file is
/// created one pump later (so the pass that posted the close request has finished).
fn drive_held_callback(backend: &mut FakeBackend, dir: &Path, held: Held) {
    let gate = dir.join("gate");
    backend.on_destroy = Some(Box::new(move || {
        let gate = gate.clone();
        std::thread::spawn(move || {
            std::thread::sleep(held.release_after);
            let _ = fs::write(&gate, "x");
        });
    }));
    if held.escape {
        let (started, go) = (dir.join("started"), dir.join("go"));
        let pending = Arc::clone(&backend.pending);
        let mut pushed_at = None;
        backend.on_pump = Some(Box::new(move |pump| match pushed_at {
            None if started.exists() => {
                pending
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .extend([
                        ck_window::NativeEvent::Key {
                            key: ck_window::Key::Escape,
                            down: true,
                            repeat: false,
                        },
                        ck_window::NativeEvent::Key {
                            key: ck_window::Key::Escape,
                            down: false,
                            repeat: false,
                        },
                    ]);
                pushed_at = Some(pump);
            }
            Some(at) if pump > at => {
                let _ = fs::write(&go, "x");
            }
            _ => {}
        }));
    }
}

/// The child's entry: a no-op in an ordinary test run, the whole child when the parent asks for a case.
#[test]
fn child() {
    let (Some(name), Some(dir)) = (std::env::var_os(CASE), std::env::var_os(DIR)) else {
        return;
    };
    child_main(&name.to_string_lossy(), &PathBuf::from(dir));
}

// ---------------------------------------------------------------------------------------------
// The parent: supervision
// ---------------------------------------------------------------------------------------------

/// Runs `name` in a fresh child under the supervisor; the marker files stay in `dir`.
fn run_child(name: &str, dir: &Path) -> Seen {
    let mut command = Command::new(std::env::current_exe().expect("this executable"));
    command
        .args([
            "--exact",
            "boundary::child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CASE, name)
        .env(DIR, dir);
    Supervised::spawn(command, DEADLINE)
        .and_then(Supervised::finish)
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

/// A fresh directory for one case, removed on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("codekarl-boundary-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("a case directory");
        Self(path)
    }

    fn has(&self, marker: &str) -> bool {
        self.0.join(marker).exists()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs the case and returns what it showed with its directory.
fn run(name: &str) -> (Seen, Dir) {
    let dir = Dir::new(name);
    let seen = run_child(name, &dir.0);
    (seen, dir)
}

/// Nothing a window or presenter owns was released: no teardown call, no drop.
fn assert_nothing_released(dir: &Dir, name: &str) {
    for released in [
        "rec-destroy_window",
        "rec-terminate",
        "rec-backend_dropped",
        "rec-presenter_dropped",
    ] {
        assert!(!dir.has(released), "{name}: {released} must not exist");
    }
}
