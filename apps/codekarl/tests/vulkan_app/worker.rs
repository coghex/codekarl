//! In-process worker entry, signal masking, keyboard filter reporter, and window driver.

use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    mem::MaybeUninit,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use super::{
    ALLOW_UNFOCUSED_UPDATES_FLAG, DEADLINE, DRIVER_DIR_ENV, DRIVER_ENV,
    EXTERNAL_FORWARDING_FIXTURE_FLAG, Mode, QUEUE_FOCUS_LOST_FOR_CK163_FLAG, activation_watch,
    ck_app_t_deminiaturize, ck_app_t_dropped_keys, ck_app_t_install_input_filter,
    ck_app_t_miniaturize, ck_app_t_post_key, ck_app_t_start_typist, ck_app_t_window_state, signal,
};

// ---------------------------------------------------------------------------------------------
// The worker
// ---------------------------------------------------------------------------------------------

/// Step 1: blocks SIGINT and SIGTERM on the calling (main) thread, so every thread created afterwards inherits them.
pub(super) fn block_signals() {
    let mut set = MaybeUninit::<libc::sigset_t>::uninit();
    // SAFETY: `sigemptyset` initialises the set it is given.
    let emptied = unsafe { libc::sigemptyset(set.as_mut_ptr()) };
    assert_eq!(emptied, 0, "sigemptyset failed");
    // SAFETY: `set` was initialised above and SIGINT is a valid signal number.
    let added = unsafe { libc::sigaddset(set.as_mut_ptr(), libc::SIGINT) };
    assert_eq!(added, 0, "sigaddset failed");
    // SAFETY: `set` was initialised above and SIGTERM is a valid signal number.
    let added = unsafe { libc::sigaddset(set.as_mut_ptr(), libc::SIGTERM) };
    assert_eq!(added, 0, "sigaddset failed");
    // SAFETY: blocks the signals of `set` on this thread only; the old mask is not wanted.
    let blocked =
        unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), std::ptr::null_mut()) };
    assert_eq!(blocked, 0, "pthread_sigmask failed");
}

/// The keys the filter has dropped so far.
pub(super) fn dropped_keys() -> u64 {
    // SAFETY: reads an atomic counter.
    unsafe { ck_app_t_dropped_keys() }
}

/// The reporter thread: publishes the filter's drop count to `path` (written whole and renamed, so a reader never sees half
/// a line), every 20 ms, until the process ends.
pub(super) fn spawn_reporter(path: PathBuf) {
    thread::spawn(move || {
        let temporary = path.with_extension("tmp");
        loop {
            if fs::write(&temporary, format!("dropped={}\n", dropped_keys())).is_ok() {
                let _ = fs::rename(&temporary, &path);
            }
            thread::sleep(Duration::from_millis(20));
        }
    });
}

/// The reporter's latest drop count, if it has written one.
pub(super) fn read_dropped(path: &Path) -> Option<u64> {
    fs::read_to_string(path)
        .ok()?
        .trim()
        .strip_prefix("dropped=")?
        .parse()
        .ok()
}

/// The longest a driver step waits for a marker or for the window's state.
const STEP: Duration = Duration::from_secs(5);

/// Waits for `path` to exist, for at most `within`.
pub(super) fn wait_for_file(path: &Path, within: Duration) -> Result<(), String> {
    let give_up = Instant::now() + within;
    while !path.exists() {
        if Instant::now() >= give_up {
            return Err(format!("{} never appeared", path.display()));
        }
        thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// The window's actual state now (see `ck_app_t_window_state`).
pub(super) fn window_state() -> i32 {
    // SAFETY: a read on the main queue of the one GLFW window; the helper takes no pointer.
    unsafe { ck_app_t_window_state() }
}

/// Leave the latest driver transition in its per-run directory so a supervisor timeout can distinguish a
/// miniaturize call that did not return from a returned request whose window state did not change.
pub(super) fn record_driver_stage(dir: &Path, stage: &str) -> Result<(), String> {
    fs::write(dir.join("driver_stage"), stage)
        .map_err(|error| format!("cannot record driver stage: {error}"))
}

/// Waits until the window's state satisfies `reached`, for at most [`STEP`] in all: a reading counts as an acknowledgement only if
/// it **finished** by the deadline (each read is itself bounded at one second by the helper, which gives an error rather than a
/// late answer), so a read begun near the deadline cannot acknowledge a state later. The failure names the state last read.
pub(super) fn wait_for_state(
    dir: &Path,
    what: &str,
    reached: impl Fn(i32) -> bool,
) -> Result<(), String> {
    let give_up = Instant::now() + STEP;
    let mut last_state = None;
    loop {
        let state = window_state();
        if last_state != Some(state) {
            record_driver_stage(dir, &format!("waiting for {what}: state={state}"))?;
            last_state = Some(state);
        }
        let in_time = Instant::now() <= give_up;
        if in_time && state >= 0 && reached(state) {
            record_driver_stage(dir, &format!("reached {what}: state={state}"))?;
            return Ok(());
        }
        if !in_time {
            return Err(format!(
                "the window was not {what} within {} s; last state read {state} (bit 0 miniaturized, bit 1 visible, negative: error)",
                STEP.as_secs()
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Leaves the marker `name` in `dir`.
pub(super) fn mark(dir: &Path, name: &str) -> Result<(), String> {
    fs::write(dir.join(name), "x").map_err(|error| format!("cannot write {name}: {error}"))
}

/// The `go` driver: once the supervisor wrote the go file, posts a **marked** Escape (it passes the filter; the owner's
/// does not).
pub(super) fn drive_go(dir: &Path) -> Result<(), String> {
    wait_for_file(&dir.join("go"), DEADLINE)?;
    // SAFETY: posts one key-down event with a NUL-terminated string that outlives the call; `postEvent:` is thread-safe.
    let posted = unsafe { ck_app_t_post_key(53, 0, 0, c"\x1b".as_ptr(), 1) };
    if posted == 1 {
        Ok(())
    } else {
        Err(format!("the marked Escape was not posted ({posted})"))
    }
}

/// The minimise drivers: on the script's request (and, in a typing run, once the filter has dropped keys) miniaturizes the
/// window, waits until it reads miniaturized and writes "minimised"; with `restore` goes on to deminiaturize it, waits until
/// it reads not miniaturized and visible, and writes "restored".
pub(super) fn drive_minimise(dir: &Path, restore: bool, typing: bool) -> Result<(), String> {
    wait_for_file(&dir.join("min_request"), DEADLINE)?;
    record_driver_stage(dir, "min_request observed")?;
    if typing {
        let give_up = Instant::now() + Duration::from_secs(30);
        while dropped_keys() == 0 {
            if Instant::now() >= give_up {
                return Err("the filter dropped no key in 30 s of typing".to_owned());
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    record_driver_stage(dir, "calling miniaturize")?;
    // SAFETY: a request on the main queue to the one GLFW window; the helper takes no pointer.
    let asked = unsafe { ck_app_t_miniaturize() };
    record_driver_stage(dir, &format!("miniaturize returned {asked}"))?;
    if asked != 1 {
        return Err(format!("the miniaturize request failed ({asked})"));
    }
    wait_for_state(dir, "miniaturized", |state| state & 1 == 1)?;
    mark(dir, "minimised")?;
    if restore {
        record_driver_stage(dir, "calling deminiaturize")?;
        // SAFETY: a request on the main queue to the one GLFW window; the helper takes no pointer.
        let asked = unsafe { ck_app_t_deminiaturize() };
        record_driver_stage(dir, &format!("deminiaturize returned {asked}"))?;
        if asked != 1 {
            return Err(format!("the deminiaturize request failed ({asked})"));
        }
        wait_for_state(dir, "restored (not miniaturized, visible)", |state| {
            state & 1 == 0 && state & 2 == 2
        })?;
        mark(dir, "restored")?;
    }
    Ok(())
}

/// Starts the window driver the supervisor asked for, if it asked for one. A driver that fails leaves its reason in
/// `driver_failed` and ends the run with SIGTERM (the application's graceful end), so the case fails at once with the state
/// the driver last read instead of at the deadline.
pub(super) fn spawn_driver(typing: bool) {
    let (Some(kind), Some(dir)) = (env::var_os(DRIVER_ENV), env::var_os(DRIVER_DIR_ENV)) else {
        return;
    };
    let dir = PathBuf::from(dir);
    thread::spawn(move || {
        let outcome = match kind.to_str() {
            Some("go") => drive_go(&dir),
            Some("restore") => drive_minimise(&dir, true, typing),
            Some("hold") => drive_minimise(&dir, false, typing),
            _ => Err(format!("unknown window driver {}", kind.display())),
        };
        if let Err(reason) = outcome {
            let _ = fs::write(dir.join("driver_failed"), reason);
            let own = std::process::id();
            let target =
                signal::target(own).expect("the current process id is a positive signal target");
            // SAFETY: `signal::target` rejects zero and out-of-range pids; this is this worker process,
            // whose signal thread takes SIGTERM (the worker blocked it on every thread).
            unsafe { libc::kill(target.get(), libc::SIGTERM) };
        }
    });
}

/// The worker: the application plus the keyboard filter. `arguments` are the mode, the report file and then the
/// application's own arguments.
pub(super) fn worker(arguments: Vec<OsString>) -> ExitCode {
    let mut arguments = arguments.into_iter();
    let (Some(mode), Some(report)) = (arguments.next(), arguments.next()) else {
        eprintln!("the worker needs a mode and a report file");
        return ExitCode::FAILURE;
    };
    let Some(mode) = mode.to_str().and_then(Mode::parse) else {
        eprintln!("unknown worker mode {}", mode.display());
        return ExitCode::FAILURE;
    };
    ck_window::test_support::open_windows_ignoring_mouse();
    ck_window::test_support::open_windows_without_activation();
    // Step 1, before anything that can create a thread.
    block_signals();
    // Step 2, before the application's first event dispatch (inside `main_entry`).
    // SAFETY: main thread; installs one local event monitor, once, before the first window.
    // SAFETY: main thread; installs one local event monitor before the first window.
    unsafe { ck_app_t_install_input_filter() };
    let report = PathBuf::from(report);
    let activation_report = report.with_extension("activation");
    activation_watch::install_report(&activation_report, false);
    if mode.typing() {
        // Step 3.
        // SAFETY: main thread, after the filter; starts one thread that only posts events.
        unsafe { ck_app_t_start_typist() };
    }
    // Step 4: created after step 1, so they inherit the block.
    spawn_reporter(report);
    spawn_driver(mode.typing());
    let mut application_arguments = arguments.collect::<Vec<_>>();
    let mut allow_unfocused_updates = false;
    let mut queue_focus_lost_for_ck163 = false;
    while let Some(argument) = application_arguments.first() {
        if argument == OsStr::new(ALLOW_UNFOCUSED_UPDATES_FLAG) {
            allow_unfocused_updates = true;
            application_arguments.remove(0);
        } else if argument == OsStr::new(QUEUE_FOCUS_LOST_FOR_CK163_FLAG) {
            queue_focus_lost_for_ck163 = true;
            application_arguments.remove(0);
        } else {
            break;
        }
    }
    if application_arguments
        .first()
        .is_some_and(|argument| argument == OsStr::new(EXTERNAL_FORWARDING_FIXTURE_FLAG))
    {
        let lines = format!(
            "installed=1\npid={}\noutcome=becameActive\nend_active=0 end_key=0 end_frontmost=1\n",
            std::process::id()
        );
        fs::write(&activation_report, lines).expect("write the synthetic activation report");
        return ExitCode::SUCCESS;
    }
    let _unfocused_updates =
        allow_unfocused_updates.then(ck_window::test_support::allow_updates_while_unfocused);
    if queue_focus_lost_for_ck163 {
        ck_window::test_support::queue_focus_lost_on_next_pump();
    }
    let result = codekarl::main_entry(application_arguments);
    activation_watch::assert_clean();
    result
}
