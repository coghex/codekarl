//! Host extension argument conversion, error/panic handling, and callback setter tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// 2. Host extensions
// ---------------------------------------------------------------------------------------------

#[test]
fn host_functions_receive_converted_arguments_and_return_plain_lua_values() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "ext_values",
        "ext.record(nil, true, 3, 2.5, 'x\\0y', '\\u{e9}', {a = 1, b = {true}}, {10, 20, 30}, {}, 1.0)\n\
         ext.record(nil, nil)\n\
         ext.record()\n\
         ext.record({[1.0] = 'a', [2.0] = 'b'}, {['k\\0'] = {}})\n\
         assert(ext.sum(40, 2) == 42)\n\
         local one, two, three = ext.pair()\n\
         assert(one == 1 and two == 'two')\n\
         assert(type(three) == 'table' and getmetatable(three) == nil)\n\
         assert(type(three.k) == 'table' and three.k[1] == true and #three.k == 1)\n\
         assert(select('#', ext.pair()) == 3)\n\
         -- 32 levels (the argument table is level 1) are accepted\n\
         local deep = {}\n\
         local cur = deep\n\
         for _ = 1, 31 do cur.n = {} cur = cur.n end\n\
         ext.record(deep)\n",
        0,
        None,
    );
    owner
        .wait_ready(BOUND)
        .expect("the main chunk's own assertions held");
    let seen = lock(&probe.seen).clone();
    assert_eq!(seen.len(), 5);
    assert_eq!(
        seen[0],
        vec![
            None,
            Some(ConfigValue::Bool(true)),
            int(3),
            Some(ConfigValue::Float(2.5)),
            text("x\u{0}y"),
            text("\u{e9}"),
            Some(ConfigValue::Table(
                [
                    ("a".to_owned(), ConfigValue::Integer(1)),
                    (
                        "b".to_owned(),
                        ConfigValue::Array(vec![ConfigValue::Bool(true)])
                    ),
                ]
                .into()
            )),
            Some(ConfigValue::Array(vec![
                ConfigValue::Integer(10),
                ConfigValue::Integer(20),
                ConfigValue::Integer(30)
            ])),
            Some(ConfigValue::Table(BTreeMap::new())),
            Some(ConfigValue::Float(1.0)),
        ]
    );
    assert_eq!(seen[1], vec![None, None], "nil positions are kept");
    assert_eq!(seen[2], Vec::new(), "no arguments is an empty slice");
    assert_eq!(
        seen[3],
        vec![
            Some(ConfigValue::Array(vec![
                ConfigValue::String("a".to_owned()),
                ConfigValue::String("b".to_owned())
            ])),
            Some(ConfigValue::Table(
                [("k\u{0}".to_owned(), ConfigValue::Table(BTreeMap::new()))].into()
            )),
        ]
    );
    let mut level = seen[4][0].clone().expect("the deep table");
    let mut levels = 1;
    while let ConfigValue::Table(entries) = level {
        match entries.get("n") {
            Some(next) => {
                level = next.clone();
                levels += 1;
            }
            None => break,
        }
    }
    assert_eq!(levels, 32);
}

#[test]
fn every_rejected_argument_is_a_named_lua_error_and_the_host_function_is_not_called() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "ext_rejects",
        "local function rejected(reason, ...)\n\
           local ok, err = pcall(ext.record, ...)\n\
           assert(ok == false, 'not rejected: ' .. reason)\n\
           err = tostring(err)\n\
           assert(err:find(\"bad argument #\", 1, true) and err:find(\"'ext.record'\", 1, true), err)\n\
           assert(err:find(reason, 1, true), reason .. ' not in: ' .. err)\n\
         end\n\
         rejected('a function', print)\n\
         rejected('a userdata', config)\n\
         rejected('a thread', coroutine.create(print))\n\
         rejected('mixed or other keys', {1, a = 2})\n\
         rejected('mixed or other keys', {[1] = 1, [3] = 3})\n\
         rejected('mixed or other keys', {[true] = 1})\n\
         rejected('mixed or other keys', {[2] = 'x'})\n\
         rejected('mixed or other keys', {[0] = 1, [1] = 2})\n\
         rejected('a function cannot be converted (at [1])', {print})\n\
         rejected('mixed or other keys', {[{}] = 1})\n\
         local deep = {}\n\
         local cur = deep\n\
         for _ = 1, 32 do cur.n = {} cur = cur.n end\n\
         rejected('deeper than 32 levels', deep)\n\
         local cycle = {}\n\
         cycle.self = cycle\n\
         rejected('deeper than 32 levels', cycle)\n\
         rejected('not valid UTF-8', string.char(255))\n\
         rejected('not valid UTF-8', {a = {string.char(255)}})\n\
         rejected('a table key is not valid UTF-8', {[string.char(255)] = 1})\n\
         rejected('a table key is not valid UTF-8', {fine = {[string.char(0xC3)] = 1}})\n\
         rejected('a function cannot be converted (at .a.b)', {a = {b = print}})\n\
         local ok, err = pcall(ext.record, 1, 2, string.char(0xC3))\n\
         assert(not ok and tostring(err):find('#3', 1, true), tostring(err))\n\
         -- valid UTF-8 and embedded NUL are accepted, so nothing above was rejected for its shape\n\
         ext.record('ok\\0', '\\u{1F600}', {['\\u{e9}'] = 1})\n",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("every rejection held");
    let seen = lock(&probe.seen).clone();
    assert_eq!(
        seen.len(),
        1,
        "the host function ran only for the accepted call: {seen:?}"
    );
    assert_eq!(seen[0][0], text("ok\u{0}"));
    assert_eq!(seen[0][1], text("\u{1F600}"));
}

#[test]
fn an_err_from_a_host_function_is_a_catchable_lua_error_with_its_text() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "ext_err",
        "local ok, err = pcall(ext.fail)\n\
         assert(ok == false and tostring(err):find('the host said no', 1, true), tostring(err))\n\
         local ok2, err2 = xpcall(ext.fail, function(e) return 'handled: ' .. tostring(e) end)\n\
         assert(ok2 == false and tostring(err2):find('handled: ', 1, true))\n\
         ext.mark('survived')\n",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("ready");
    assert_eq!(probe.marks(), ["survived"]);

    let (mut owner, _dir) = probe.spawn("ext_err_uncaught", "ext.fail()", 0, None);
    let error = owner.wait_ready(BOUND).expect_err("uncaught");
    assert!(
        script_error(&error, "ext_err_uncaught")
            .0
            .contains("the host said no")
    );
}

#[test]
fn the_main_chunk_can_call_the_extension_and_it_is_installed_after_the_standard_surface() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "ext_main",
        "log.info('has ext: ' .. type(ext) .. ' ' .. type(ext.sum) .. ' ' .. type(config))\n\
         assert(ext.sum(1, 2) == 3)\n",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("ready");
    assert_eq!(
        records("ext_main"),
        ["INFO has ext: table function userdata"]
    );
}

#[test]
fn a_panicking_extension_function_ends_the_owner_as_a_panic_even_under_pcall_and_xpcall() {
    let cases: [(&str, &str); 7] = [
        ("panic_direct", "ext.boom()\next.mark('after')"),
        ("panic_pcall", "pcall(ext.boom)\next.mark('after')"),
        (
            "panic_xpcall",
            "xpcall(ext.boom, function(e) ext.mark('handler') return e end)\next.mark('after')",
        ),
        (
            "panic_resume",
            "local co = coroutine.create(ext.boom)\ncoroutine.resume(co)\next.mark('after')",
        ),
        (
            "panic_loop",
            "for _ = 1, 100000 do pcall(ext.boom) ext.mark('loop') end\next.mark('after')",
        ),
        (
            "panic_nested",
            "pcall(function() pcall(function() pcall(ext.boom) ext.mark('inner') end) ext.mark('middle') end)\next.mark('after')",
        ),
        (
            "panic_wrapped",
            "local f = coroutine.wrap(function() pcall(ext.boom) ext.mark('co') end)\npcall(f)\next.mark('after')",
        ),
    ];
    for (name, script) in cases {
        let probe = Probe::new();
        let dropped = track_state_drop(name, |_| {});
        let (mut owner, _dir) = probe.spawn(name, script, 0, None);
        let error = owner.wait_ready(BOUND).expect_err(name);
        assert!(
            matches!(&error, VmError::Panicked { owner: named, message }
                if named == name && message.contains("boom msg")),
            "{name}: {error:?}"
        );
        assert_eq!(owner.state(), VmState::Ending);
        assert!(owner.wait_finished(BOUND), "{name}");
        assert!(
            dropped.load(Ordering::SeqCst),
            "{name}: the state was dropped"
        );
        assert!(
            probe.marks().is_empty(),
            "{name}: no further Lua ran, handler included: {:?}",
            probe.marks()
        );
    }
}

#[test]
fn a_panic_with_an_owned_string_payload_keeps_its_message_and_is_not_a_cancellation() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "panic_owned",
        "pcall(ext.boom_text)\next.mark('after')",
        0,
        None,
    );
    let error = owner.wait_ready(BOUND).expect_err("panicked");
    assert!(
        matches!(&error, VmError::Panicked { message, .. } if message == "owned boom msg"),
        "{error:?}"
    );
    assert!(!matches!(error, VmError::Cancelled { .. }));
    assert!(owner.wait_finished(BOUND));
    assert!(probe.marks().is_empty());
}

#[test]
fn a_panic_in_startup_and_in_shutdown_is_terminal_through_the_lifecycle_waits() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.spawn(
        "panic_startup",
        "function startup() pcall(ext.boom) ext.mark('after') end",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.request_start().expect("sent");
    let error = poll_until_done(&mut owner, poll_started).expect_err("startup panicked");
    assert!(matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")));
    assert!(owner.wait_finished(BOUND));
    assert!(probe.marks().is_empty());

    let (mut owner, _dir) = probe.spawn(
        "panic_shutdown",
        "function shutdown() xpcall(ext.boom, function() ext.mark('handler') end) ext.mark('after') end",
        0,
        None,
    );
    owner.wait_ready(BOUND).expect("ready");
    let error = owner.stop(BOUND).expect_err("shutdown panicked");
    assert!(matches!(&error, VmError::Panicked { message, .. } if message.contains("boom msg")));
    assert!(owner.wait_finished(BOUND));
    assert!(probe.marks().is_empty());
}

#[test]
fn an_invalid_extension_is_refused_by_spawn_and_no_thread_starts() {
    let dir = Dir::new();
    let entry = dir.script("");
    let function = || host(|_| Ok(Vec::new()));
    let cases: Vec<(&str, Extension)> = vec![
        ("ext_bad_empty", Extension::new("")),
        ("ext_bad_upper", Extension::new("Bad")),
        ("ext_bad_dash", Extension::new("has-dash")),
        ("ext_bad_log", Extension::new("log")),
        ("ext_bad_config", Extension::new("config")),
        ("ext_bad_string", Extension::new("string")),
        ("ext_bad_startup", Extension::new("startup")),
        (
            "ext_bad_function_twice",
            Extension::new("ok")
                .function("f", function())
                .function("f", function()),
        ),
        (
            "ext_bad_function_setter",
            Extension::new("ok")
                .function("f", function())
                .callback("f", "x"),
        ),
        (
            "ext_bad_setter_twice",
            Extension::new("ok").callback("s", "x").callback("s", "y"),
        ),
        (
            "ext_bad_callback_twice",
            Extension::new("ok").callback("s", "x").callback("t", "x"),
        ),
        (
            "ext_bad_name",
            Extension::new("ok").function("not-ident", function()),
        ),
        (
            "ext_bad_empty_name",
            Extension::new("ok").function("", function()),
        ),
        (
            "ext_bad_callback_name",
            Extension::new("ok").callback("s", "1x"),
        ),
    ];
    for (name, extension) in cases {
        let mut settings = VmSettings::new(name, entry.clone(), super::super::empty_config());
        settings.extensions = vec![extension];
        let error = VmOwner::spawn(settings).expect_err(name);
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::InvalidInput,
            "{name}: {error}"
        );
        assert!(!hooks::was_spawned(name), "{name}: no thread was created");
    }
    let mut settings = VmSettings::new("ext_fine", entry, super::super::empty_config());
    settings.extensions = vec![
        Extension::new("window_2")
            .function("open", function())
            .callback("on_close", "close"),
    ];
    let mut owner = VmOwner::spawn(settings).expect("a valid extension");
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
}

#[test]
fn every_global_a_fresh_state_defines_is_reserved() {
    let lua = Lua::new_with(StdLib::ALL_SAFE, LuaOptions::default()).expect("a state");
    let mut checked = 0;
    for pair in lua.globals().pairs::<String, mlua::Value>() {
        let (name, _) = pair.expect("a global");
        if crate::owner::valid_name(&name) {
            checked += 1;
            assert!(
                Extension::new(&name).validate().is_err(),
                "`{name}` is a standard global and must be reserved"
            );
        }
    }
    assert!(checked >= 20, "the check looked at {checked} globals");
}

#[test]
fn settings_default_to_no_extensions_no_calls_and_no_wake_and_show_a_wake_as_present() {
    let settings = VmSettings::new("s", "entry.lua", super::super::empty_config());
    assert!(settings.extensions.is_empty());
    assert_eq!(settings.call_limit, 0);
    assert!(settings.on_report.is_none());
    assert!(format!("{settings:?}").contains("on_report: \"absent\""));
    let mut with_wake = settings.clone();
    with_wake.on_report = Some(Arc::new(|| {}));
    assert!(format!("{with_wake:?}").contains("on_report: \"present\""));
    with_wake.extensions = vec![Extension::new("ext").callback("on_x", "x")];
    assert!(format!("{with_wake:?}").contains("Extension"));
}

#[test]
fn setters_register_replace_and_clear_callbacks_and_reject_anything_else() {
    let probe = Probe::new();
    let (mut owner, _dir) = probe.started(
        "setters",
        "local function rejects(...)\n\
           local ok, err = pcall(ext.on_add, ...)\n\
           assert(ok == false and tostring(err):find('function or nil expected', 1, true), tostring(err))\n\
         end\n\
         rejects(5)\nrejects('x')\nrejects({})\nrejects(true)\nrejects()\n\
         ext.on_add(function() return 'first' end)\n\
         ext.on_add(function() return 'second' end)\n\
         ext.on_echo(function() return 'echo' end)\n\
         ext.on_echo(nil)\n\
         function startup() end\n",
        4,
    );
    owner.post("add", Vec::new()).expect("posted");
    owner.post("echo", Vec::new()).expect("posted");
    let first = next_result(&mut owner);
    assert_eq!(
        returned(&first),
        [text("second")],
        "the second registration replaced the first"
    );
    let second = next_result(&mut owner);
    assert_eq!(
        second.outcome,
        CallOutcome::NotRegistered,
        "nil cleared the callback"
    );
    owner.stop(BOUND).expect("stopped");
}
