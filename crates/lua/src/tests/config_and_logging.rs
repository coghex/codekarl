//! Logging levels, read-only config proxies, no-logger fast path, and spawn validation tests.

use super::*;

// ---------------------------------------------------------------------------------------------
// 9. Host surface
// ---------------------------------------------------------------------------------------------

#[test]
fn log_writes_every_level_in_the_owners_category() {
    let (mut owner, _dir) = spawn(
        "host_log",
        "log.error('e') log.warn('w') log.info('i') log.debug('d') log.trace('t')\n\
         log.info(42) log.info(true) log.info(nil)\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    assert_eq!(
        records("host_log"),
        [
            "ERROR e",
            "WARN w",
            "INFO i",
            "DEBUG d",
            "TRACE t",
            "INFO 42",
            "INFO true",
            "INFO nil"
        ]
    );
}

fn sample_config() -> ConfigValue {
    let mut nested = BTreeMap::new();
    nested.insert("inner".to_owned(), ConfigValue::Integer(7));
    nested.insert(
        "list".to_owned(),
        ConfigValue::Array(vec![ConfigValue::Integer(10), ConfigValue::Integer(20)]),
    );
    let mut top = BTreeMap::new();
    top.insert("name".to_owned(), ConfigValue::String("x".to_owned()));
    top.insert("count".to_owned(), ConfigValue::Integer(3));
    top.insert("ratio".to_owned(), ConfigValue::Float(1.5));
    top.insert("on".to_owned(), ConfigValue::Bool(true));
    top.insert("nested".to_owned(), ConfigValue::Table(nested));
    top.insert(
        "items".to_owned(),
        ConfigValue::Array(vec![
            ConfigValue::String("a".to_owned()),
            ConfigValue::String("b".to_owned()),
            ConfigValue::String("c".to_owned()),
        ]),
    );
    ConfigValue::Table(top)
}

const CONFIG_SCRIPT: &str = "
local function report(label, value) log.info(label .. '=' .. tostring(value)) end
report('name', config.name)
report('count', config.count)
report('ratio', config.ratio)
report('on', config.on)
report('inner', config.nested.inner)
report('list2', config.nested.list[2])
report('len', #config.items)
report('missing', config.nothing)
local keys = {}
for k in pairs(config) do keys[#keys + 1] = k end
table.sort(keys)
report('keys', table.concat(keys, ','))
local items = {}
for i, v in ipairs(config.items) do items[#items + 1] = i .. v end
report('ipairs', table.concat(items, ','))
local pairs_items = {}
for k, v in pairs(config.items) do pairs_items[#pairs_items + 1] = k .. v end
report('pairs-array', table.concat(pairs_items, ','))
local function attempt(label, f)
  local ok, err = pcall(f)
  report(label, ok and 'allowed' or 'refused')
  return err
end
attempt('set-existing', function() config.name = 'y' end)
attempt('set-new', function() config.extra = 1 end)
attempt('nested-existing', function() config.nested.inner = 8 end)
attempt('nested-new', function() config.nested.extra = 1 end)
attempt('array-set', function() config.items[1] = 'q' end)
report('rawset-error', attempt('rawset', function() rawset(config, 'name', 'z') end))
attempt('rawset-nested', function() rawset(config.nested, 'inner', 9) end)
attempt('rawset-new', function() rawset(config, 'fresh', 1) end)
attempt('after-rawset-assign', function() config.fresh = 2 end)
report('name-after', config.name)
report('inner-after', config.nested.inner)
report('fresh-after', config.fresh)
";

#[test]
fn config_reads_nested_values_and_refuses_every_write() {
    let (mut owner, _dir) = spawn_with("host_config", CONFIG_SCRIPT, sample_config());
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    let lines = records("host_config");
    let find = |label: &str| -> String {
        let prefix = format!("INFO {label}=");
        lines
            .iter()
            .find_map(|line| line.strip_prefix(&prefix).map(str::to_owned))
            .unwrap_or_else(|| panic!("no `{label}` line in {lines:?}"))
    };
    assert_eq!(find("name"), "x");
    assert_eq!(find("count"), "3");
    assert_eq!(find("ratio"), "1.5");
    assert_eq!(find("on"), "true");
    assert_eq!(find("inner"), "7");
    assert_eq!(find("list2"), "20");
    assert_eq!(find("len"), "3");
    assert_eq!(find("missing"), "nil");
    assert_eq!(find("keys"), "count,items,name,nested,on,ratio");
    assert_eq!(find("ipairs"), "1a,2b,3c");
    assert_eq!(find("pairs-array"), "1a,2b,3c");
    for refused in [
        "set-existing",
        "set-new",
        "nested-existing",
        "nested-new",
        "array-set",
        "rawset",
        "rawset-nested",
        "rawset-new",
        "after-rawset-assign",
    ] {
        assert_eq!(find(refused), "refused", "{refused}");
    }
    assert!(find("rawset-error").contains("table expected"), "{lines:?}");
    assert_eq!(find("name-after"), "x");
    assert_eq!(find("inner-after"), "7");
    assert_eq!(find("fresh-after"), "nil");
}

#[test]
fn non_string_log_messages_convert_exactly_like_lua_tostring() {
    let (mut owner, _dir) = spawn(
        "host_tostring",
        "local values = {1.0, -0.0, 3, 0.1, 1e100, math.huge, -math.huge, true, false, 'text',\n\
           setmetatable({}, {__tostring = function() return 'custom' end})}\n\
         for _, value in ipairs(values) do log.info(value) log.info(tostring(value)) end\n\
         log.info(nil) log.info(tostring(nil))\n\
         local ok = pcall(function()\n\
           log.info(setmetatable({}, {__tostring = function() error('conversion failed') end}))\n\
         end)\n\
         log.info('conversion-error-propagates=' .. tostring(not ok))\n\
         tostring = function() return 'hijacked' end\n\
         log.info(2.0)\n",
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    let lines = records("host_tostring");
    // Each value logged directly is the line the script's own `tostring` of it gives, next to it.
    let (pairs, rest) = lines.split_at(24);
    for pair in pairs.chunks(2) {
        assert_eq!(pair[0], pair[1], "{pairs:?}");
    }
    // Lua's own spellings (not Rust's): an integral float keeps its `.0`, negative zero its sign.
    assert_eq!(pairs[0], "INFO 1.0");
    assert_eq!(pairs[2], "INFO -0.0");
    assert_eq!(pairs[20], "INFO custom");
    assert_eq!(rest, ["INFO conversion-error-propagates=true", "INFO 2.0"]);
}

#[test]
fn array_proxies_take_integral_float_keys_as_lua_tables_do() {
    let (mut owner, _dir) = spawn_with(
        "host_floatkey",
        "local function report(label, value) log.info(label .. '=' .. tostring(value)) end\n\
         report('one', config.items[1])\n\
         report('one-float', config.items[1.0])\n\
         report('three-float', config.items[3.0])\n\
         report('fraction', config.items[1.5])\n\
         report('zero', config.items[0.0])\n\
         report('negative-zero', config.items[-0.0])\n\
         report('past-the-end', config.items[4.0])\n\
         report('huge', config.items[2^63])\n\
         report('nan', config.items[0/0])\n\
         report('infinity', config.items[math.huge])\n",
        sample_config(),
    );
    owner.wait_ready(BOUND).expect("ready");
    owner.stop(BOUND).expect("stopped");
    assert_eq!(
        records("host_floatkey"),
        [
            "INFO one=a",
            "INFO one-float=a",
            "INFO three-float=c",
            "INFO fraction=nil",
            "INFO zero=nil",
            "INFO negative-zero=nil",
            "INFO past-the-end=nil",
            "INFO huge=nil",
            "INFO nan=nil",
            "INFO infinity=nil",
        ]
    );
}

#[test]
fn with_no_logger_installed_log_returns_before_converting_anything() {
    let exe = std::env::current_exe().expect("the test binary");
    let child = Command::new(exe)
        .args([
            "--exact",
            "tests::no_logger_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("CK_LUA_NOLOGGER_CHILD", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the child starts");
    let mut reaper = Reaper(child);
    let stdout = pump(reaper.0.stdout.take().expect("piped stdout"));
    let stderr = pump(reaper.0.stderr.take().expect("piped stderr"));
    let give_up = Instant::now() + BOUND;
    let status = loop {
        if let Some(status) = reaper.0.try_wait().expect("the child can be polled") {
            break status;
        }
        assert!(Instant::now() < give_up, "the child did not finish");
        thread::sleep(Duration::from_millis(5));
    };
    let mut out = Vec::new();
    while let Ok(bytes) = stdout.recv_timeout(Duration::from_millis(200)) {
        out.extend_from_slice(&bytes);
    }
    let mut err = Vec::new();
    while let Ok(bytes) = stderr.recv_timeout(Duration::from_millis(200)) {
        err.extend_from_slice(&bytes);
    }
    let (out, err) = (String::from_utf8_lossy(&out), String::from_utf8_lossy(&err));
    assert!(status.success(), "the child failed: {status}\n{out}\n{err}");
    assert!(out.contains("no-logger-ok"), "{out}");
}

#[test]
fn an_invalid_name_is_refused_before_a_thread_starts() {
    let dir = Dir::new();
    let entry = dir.script("");
    for name in ["", "Bad", "has-dash", "with space", "dotted.name", "ünï"] {
        let error = VmOwner::spawn(VmSettings::new(name, entry.clone(), empty_config()))
            .expect_err("an invalid name");
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{name:?}");
    }
    for name in ["ui", "gameplay", "vm_2", "_x", "0"] {
        let mut owner = VmOwner::spawn(VmSettings::new(name, entry.clone(), empty_config()))
            .expect("a valid name");
        owner.wait_ready(BOUND).expect("ready");
        owner.stop(BOUND).expect("stopped");
    }
}

#[test]
fn a_missing_entry_script_is_a_script_error() {
    let dir = Dir::new();
    let mut owner = VmOwner::spawn(VmSettings::new(
        "no_entry",
        dir.0.join("absent.lua"),
        empty_config(),
    ))
    .expect("the thread starts");
    let error = owner.wait_ready(BOUND).expect_err("no such script");
    let (message, traceback) = script_error(&error, "no_entry");
    assert!(message.contains("absent.lua"), "{message}");
    assert!(!traceback.is_empty());
}
