//! Settings real-mapper persistence, modal z-order stacking, and slider geometry tests.

use super::*;

#[test]
fn settings_capture_reaches_the_real_mapper_and_persists_in_a_private_settings_file() {
    let (_directory, mut rig, settings_path, config_path) = settings_mapper_rig();
    settings_mapper_capture_and_swap(&mut rig, &settings_path);
    settings_mapper_replace_cancel_escape_and_defaults(&mut rig, &settings_path, &config_path);
}

fn settings_mapper_rig() -> (
    crate::testing::Dir,
    Rig,
    std::path::PathBuf,
    std::path::PathBuf,
) {
    let directory = crate::testing::Dir::new();
    let config_path = directory.0.join("config.toml");
    std::fs::write(&config_path, "[game]\nscenario = '.'\n").expect("private test config");
    let config = crate::config::load(&config_path).expect("load private config");
    let settings_path = config.settings_file.clone().expect("settings path");
    let requests = ck_window::Requests::new();
    let reader = requests.reader();
    let runtime = crate::settings::Runtime::new_with_requests(
        &config,
        None,
        Some(requests.writer(ck_window::Notifier::new())),
    )
    .expect("production settings runtime");
    let script = format!(
        "{PRELUDE}\n{MENU}\n\
         local focus_action, focus_index = 'game_quicksave', 2\n\
         local p_captured = false\n\
         menu.open(VIEW)\n\
         local settings_window = require('lib.settings_window')\n\
         function on_frame(update)\n\
           if update.capture ~= nil then\n\
             if update.capture.kind == 'cancelled' then\n\
               focus_action, focus_index = 'close', 1\n\
             elseif update.capture.value == 'KeyP' then\n\
               if p_captured then\n\
                 focus_action, focus_index = 'game_quickload', 2\n\
               else\n\
                 focus_action, focus_index = 'time_pause', 1\n\
                 p_captured = true\n\
               end\n\
             elseif update.capture.value == 'F5' then\n\
               focus_action, focus_index = 'time_pause', 2\n\
             elseif update.capture.value == 'Space' then\n\
               focus_action, focus_index = 'game_quickload', 2\n\
             end\n\
           end\n\
           if update.width ~= VIEW.width or update.height ~= VIEW.height then\n\
             VIEW.width, VIEW.height = update.width, update.height\n\
             windows.update_viewport(VIEW.width, VIEW.height)\n\
             menu.relayout()\n\
           end\n\
           mark_buttons()\n\
           local current = settings_window.current()\n\
           if current ~= nil then\n\
             if current.selected == 'input' and current.waiting == nil and current.prompt == nil then\n\
               local slots = current.controls.key_slots[focus_action]\n\
               local target = slots ~= nil and slots[focus_index] or nil\n\
               if target ~= nil then current.page:set_scroll(math.max(0, target.y - 100 * P)) end\n\
             end\n\
             for name, tab in pairs(current.tabs) do\n\
               local x, y, w, h = hit_rect(tab.key)\n\
               mark('settings_tab_' .. name, x + w / 2, y + h / 2)\n\
             end\n\
             for action, slots in pairs(current.controls.key_slots or {{}}) do\n\
               for index, slot in ipairs(slots) do\n\
                 local x, y, w, h = hit_rect(slot.key)\n\
                 mark('settings_slot_' .. action .. '_' .. index, x + w / 2, y + h / 2)\n\
               end\n\
             end\n\
             local defaults = current.controls.defaults\n\
             if defaults ~= nil then\n\
               local x, y, w, h = hit_rect(defaults.key)\n\
               mark('settings_control_defaults', x + w / 2, y + h / 2)\n\
             end\n\
             if current.prompt ~= nil then\n\
               for _, b in ipairs(current.prompt.buttons or {{}}) do\n\
                 local x, y, w, h = hit_rect(b.key)\n\
                 mark('settings_prompt_' .. line_text(b.line), x + w / 2, y + h / 2)\n\
               end\n\
             end\n\
           end\n\
         end\n",
    );
    let mut rig = Rig::new_fixture_body_with_requests(&script, runtime.extension(), reader);
    rig.mapper.replace_bindings(config.bindings.clone());
    rig.deliver_fixture_frame_at(800, 600, 2);
    click_marked(&mut rig, "settings");
    click_marked(&mut rig, "settings_tab_input");
    (directory, rig, settings_path, config_path)
}

fn settings_mapper_capture_and_swap(rig: &mut Rig, settings_path: &std::path::Path) {
    click_marked(rig, "settings_slot_game_quicksave_2");
    assert_capture_armed(rig);
    capture_mapper_key(rig, ck_input::Key::KeyP);
    let first = rig
        .apply_settings_requests()
        .bindings
        .expect("the first key is live");
    assert_binding_names(&first, "game_quicksave", &["F5", "KeyP"]);
    let first_file = std::fs::read_to_string(settings_path).expect("private settings persisted");
    assert!(first_file.contains("game_quicksave = [\"F5\", \"KeyP\"]"));
    assert_binding_names(rig.mapper.bindings(), "time_pause", &["Space"]);

    release_mapper_key(rig, ck_input::Key::KeyP);
    click_marked(rig, "settings_slot_time_pause_1");
    assert_capture_armed(rig);
    capture_mapper_key(rig, ck_input::Key::F5);
    release_mapper_key(rig, ck_input::Key::F5);
    assert_binding_names(rig.mapper.bindings(), "time_pause", &["Space"]);
    assert_binding_names(rig.mapper.bindings(), "game_quicksave", &["F5", "KeyP"]);
    let before_swap = std::fs::read(settings_path).expect("bytes before swap");
    click_marked(rig, "settings_prompt_swap");
    let swapped = rig
        .apply_settings_requests()
        .bindings
        .expect("swap publishes one complete binding set");
    assert_binding_names(&swapped, "time_pause", &["F5"]);
    assert_binding_names(&swapped, "game_quicksave", &["Space", "KeyP"]);
    let after_swap = std::fs::read(settings_path).expect("bytes after swap");
    assert_ne!(before_swap, after_swap);
    let swapped_file = String::from_utf8(after_swap).expect("settings are UTF-8");
    assert!(swapped_file.contains("time_pause = [\"F5\"]"));
    assert!(swapped_file.contains("game_quicksave = [\"Space\", \"KeyP\"]"));

    let space_tick = press_mapper_key(rig, ck_input::Key::Space);
    assert!(space_tick.transitions.iter().any(|transition| {
        transition.action == "game_quicksave" && transition.edge == Edge::Press
    }));
    release_mapper_key(rig, ck_input::Key::Space);
    let pause_tick = press_mapper_key(rig, ck_input::Key::F5);
    assert!(
        pause_tick.transitions.iter().any(|transition| {
            transition.action == "time_pause" && transition.edge == Edge::Press
        })
    );
    release_mapper_key(rig, ck_input::Key::F5);
}

fn settings_mapper_replace_cancel_escape_and_defaults(
    rig: &mut Rig,
    settings_path: &std::path::Path,
    config_path: &std::path::Path,
) {
    click_marked(rig, "settings_slot_time_pause_2");
    assert_capture_armed(rig);
    capture_mapper_key(rig, ck_input::Key::Space);
    release_mapper_key(rig, ck_input::Key::Space);
    click_marked(rig, "settings_prompt_replace");
    let replaced = rig
        .apply_settings_requests()
        .bindings
        .expect("replace publishes one complete binding set");
    assert_binding_names(&replaced, "time_pause", &["F5", "Space"]);
    assert_binding_names(&replaced, "game_quicksave", &["KeyP"]);

    click_marked(rig, "settings_slot_game_quickload_2");
    assert_capture_armed(rig);
    capture_mapper_key(rig, ck_input::Key::KeyP);
    release_mapper_key(rig, ck_input::Key::KeyP);
    let before_cancel = std::fs::read(settings_path).expect("bytes before cancel");
    let cancel_point = point(rig, "settings_prompt_cancel");
    assert!(
        rig.key_at(cancel_point.0, cancel_point.1)
            .is_some_and(|key| key.starts_with("button_")),
        "cancel button is topmost at {cancel_point:?}: {:?}",
        rig.key_at(cancel_point.0, cancel_point.1)
    );
    click_at(rig, cancel_point);
    assert!(rig.apply_settings_requests().bindings.is_none());
    assert_eq!(
        std::fs::read(settings_path).expect("cancel leaves settings untouched"),
        before_cancel
    );

    click_marked(rig, "settings_slot_game_quickload_2");
    assert_capture_armed(rig);
    rig.mapper.key(ck_input::Key::Escape, true, false);
    let escape = rig.mapper.snapshot();
    assert!(
        escape.transitions.is_empty(),
        "Escape is owned by the waiting capture"
    );
    assert_eq!(
        rig.mapper.take_close_presses(),
        0,
        "capture does not request a close"
    );
    let sequence = escape.sequence;
    rig.link
        .input(&tick(escape))
        .expect("Escape capture tick is consumed");
    rig.mapper.acknowledge(sequence);
    rig.deliver_fixture_frame();
    assert!(rig.controls.keys_blocked(), "the pause menu stays open");
    assert!(
        point(rig, "settings_slot_close_1").0 > 0.0,
        "settings stays open"
    );
    assert!(rig.apply_settings_requests().bindings.is_none());
    release_mapper_key(rig, ck_input::Key::Escape);

    let fixed_menu_slot = point(rig, "settings_slot_close_1");
    click_at(rig, fixed_menu_slot);
    assert!(
        rig.apply_settings_requests().capture.is_none(),
        "the fixed menu row cannot arm capture"
    );
    let defaults_point = point(rig, "settings_control_defaults");
    let defaults_key = rig.key_at(defaults_point.0, defaults_point.1);
    assert!(
        defaults_key
            .as_deref()
            .is_some_and(|key| key.starts_with("button_")),
        "defaults button is the hit at {defaults_point:?}: {defaults_key:?}"
    );
    click_at(rig, defaults_point);
    let defaults = rig
        .apply_settings_requests()
        .bindings
        .expect("defaults publish to the mapper");
    assert_binding_names(&defaults, "time_pause", &["Space"]);
    assert_binding_names(&defaults, "game_quicksave", &["F5"]);
    let default_file = std::fs::read_to_string(settings_path).expect("defaults persisted");
    assert!(!default_file.contains("[input.bindings]"));
    let next_run = crate::config::load(config_path).expect("a new run reloads private settings");
    assert_binding_names(&next_run.bindings, "time_pause", &["Space"]);
    assert_binding_names(&next_run.bindings, "game_quicksave", &["F5"]);
}

fn assert_capture_armed(rig: &mut Rig) {
    let capture = rig.apply_settings_requests().capture;
    assert!(
        matches!(capture, Some(ck_window::CaptureRequest::Arm(ref id)) if !id.is_empty()),
        "the UI requests mapper capture for its active slot: {capture:?}"
    );
}

fn capture_mapper_key(rig: &mut Rig, key: ck_input::Key) {
    assert!(
        rig.mapper.capture_active(),
        "capture must be armed before {key:?}"
    );
    rig.mapper.key(key, true, false);
    let captured = rig.mapper.snapshot();
    assert!(
        captured.transitions.is_empty(),
        "a key claimed by capture never reaches a game action: {key:?}, {:?}",
        captured.transitions
    );
    let sequence = captured.sequence;
    rig.link
        .input(&tick(captured))
        .expect("capture tick is consumed");
    rig.mapper.acknowledge(sequence);
    rig.deliver_fixture_frame();
}

fn assert_binding_names(bindings: &ck_input::Bindings, action: &str, expected: &[&str]) {
    let names: Vec<_> = bindings
        .action(action)
        .expect("known player action")
        .bindings()
        .iter()
        .map(|binding| binding.key().name())
        .collect();
    assert_eq!(names, expected, "{action}");
}

#[test]
fn settings_close_x_returns_to_the_open_menu_without_releasing_its_key_block() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r#"
expect(require("lib.settings_window").current() ~= nil)
mark_settings()
"#,
        r#"
expect(menu.is_open(), "the settings x leaves the menu open")
expect(require("lib.settings_window").current() == nil)
eq(count_hits("menu_backdrop_"), 1)
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_close");
    rig.opened();
    assert_eq!(
        sent(&rig),
        [Control::Pause],
        "closing settings adds no game control"
    );
    assert!(rig.controls.keys_blocked());
}

#[test]
fn closing_the_menu_closes_its_settings_child_and_releases_the_key_block() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r#"
local settings = require("lib.settings_window").current()
expect(settings ~= nil and menu.is_open())
menu.close()
expect(not menu.is_open(), "the parent menu closed")
expect(require("lib.settings_window").current() == nil, "closing the parent closes settings")
eq(count_hits("window_frame_"), 0)
eq(count_hits("menu_backdrop_"), 0)
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    assert!(!rig.controls.keys_blocked());
    assert_eq!(
        sent(&rig),
        [Control::Pause],
        "closing both windows sends no additional control"
    );
}

#[test]
fn late_windows_stay_under_the_menu_backdrop_and_escape_closes_modal_windows_first() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r#"
late_created_clicks, late_raised_clicks = 0, 0
late_created = windows.new{title="late created", content_width=90*P, content_height=50*P, x=20*P, y=20*P}
button.new{x=0,y=0,text="created",group=late_created.content,owner=late_created,on_click=function() late_created_clicks=late_created_clicks+1 end}
late_raised = windows.new{title="late raised", content_width=90*P, content_height=50*P, x=300*P, y=20*P}
button.new{x=0,y=0,text="raised",group=late_raised.content,owner=late_raised,on_click=function() late_raised_clicks=late_raised_clicks+1 end}
late_raised:raise()
expect(require("lib.settings_window").current() ~= nil and windows.top() == require("lib.settings_window").current().window,
  "the modal settings window remains the top eligible window")
mark("late_created", 30*P, 50*P)
mark("late_raised", 310*P, 50*P)
"#,
        r#"
eq(late_created_clicks, 0) eq(late_raised_clicks, 0)
expect(require("lib.settings_window").current() == nil, "Escape closes settings first")
expect(menu.is_open() and not late_created.closed and not late_raised.closed)
"#,
        r#"
expect(not menu.is_open(), "the next Escape closes the menu")
expect(not late_created.closed and not late_raised.closed, "covered windows remain open")
"#,
        r#"
eq(late_created_clicks + late_raised_clicks, 1, "late windows take input again after the menu closes")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    let made = point(&rig, "late_created");
    let raised = point(&rig, "late_raised");
    assert!(key_at(&rig, made).starts_with("menu_backdrop_"));
    click_at(&mut rig, made);
    assert!(key_at(&rig, raised).starts_with("menu_backdrop_"));
    click_at(&mut rig, raised);
    assert!(rig.escape());
    rig.opened();
    assert_eq!(
        sent(&rig),
        [Control::Pause],
        "Escape from settings sends no additional game control"
    );
    assert!(
        rig.controls.keys_blocked(),
        "Escape leaves the menu key block on"
    );
    assert!(rig.escape());
    rig.opened();
    click_marked(&mut rig, "late_created");
    rig.opened();
}

#[test]
fn a_window_that_predates_the_menu_stays_under_its_backdrop_when_raised() {
    let mut rig = menu_rig(
        &format!(
            r#"
{SETTINGS_HOST}
{SETTINGS_MARKS}
preexisting_clicks = 0
preexisting = windows.new{{title="preexisting", content_width=90*P, content_height=50*P, x=20*P, y=20*P}}
preexisting_button = require("lib.button").new{{x=0,y=0,text="preexisting",group=preexisting.content,owner=preexisting,
  on_click=function() preexisting_clicks=preexisting_clicks+1 end}}
menu.open(VIEW)
mark_buttons()
"#
        ),
        &[
            r#"
expect(menu.is_open())
preexisting:raise()
menu_button("settings").on_click()
local x, y, w, h = hit_rect(preexisting_button.key)
mark("preexisting_button", x + w / 2, y + h / 2)
"#,
            r#"
eq(preexisting_clicks, 0, "the backdrop blocks a pre-existing window that was raised")
"#,
            r#"
expect(menu.is_open() and require("lib.settings_window").current() == nil,
  "Escape closes settings but leaves the menu open")
expect(not preexisting.closed, "the older window remains open")
"#,
            r#"
expect(not menu.is_open(), "the next Escape closes the menu")
expect(not preexisting.closed, "the older window remains open")
"#,
            r#"eq(preexisting_clicks, 1, "the older window receives input again after the menu closes")"#,
        ],
    );
    rig.opened();
    let button = point(&rig, "preexisting_button");
    assert!(key_at(&rig, button).starts_with("menu_backdrop_"));
    click_at(&mut rig, button);
    rig.opened();
    assert!(rig.escape());
    rig.opened();
    assert!(rig.escape());
    rig.opened();
    click_at(&mut rig, button);
    rig.opened();
}

/// The Lua both slider-geometry tests share: the labels of the page by their text, and one slider's checks. A row at `y` has its label
/// and value text at `y + 2`, its knob (3 by 7) from `y + 4` and its track (2 high) at `y + 7` (the mock-up's `slider_row`), so a slider
/// is checked against its own label's place; the press and drag region must cover the drawn knob and track.
const SLIDER_GEOMETRY: &str = r#"
function page_labels(s)
  local labels = {}
  for _, line in ipairs(lines_in(s.page.group)) do labels[line_text(line)] = line end
  return labels
end
function check_slider(s, labels, name)
  local c = s.controls[name]
  expect(labels[name] ~= nil, name .. " has its label")
  local row_label_y = labels[name].y
  local knob, track, fill = scene.quads[c.knob], scene.quads[c.track], scene.quads[c.fill]
  eq(knob.y, row_label_y + 2 * P, name .. ": the knob's top is the row's y + 4")
  eq(knob.w, 3 * P, name .. ": the knob is 3 wide") eq(knob.h, 7 * P, name .. ": and 7 tall")
  eq(track.y, row_label_y + 5 * P, name .. ": the track's top is the row's y + 7")
  eq(track.h, 2 * P, name .. ": the track is 2 high")
  eq(fill.y, track.y, name .. ": the fill is on the track") eq(fill.h, 2 * P)
  local hx, hy, hw, hh = hit_rect(c.key)
  for _, part in ipairs({{"knob", knob}, {"track", track}}) do
    local x, y, w, h = quad_at(part[2])
    expect(hx <= x and hy <= y and hx + hw >= x + w and hy + hh >= y + h, name .. ": the press region covers the drawn " .. part[1])
  end
  return row_label_y
end
"#;

#[test]
fn the_general_tab_labels_show_delay_and_places_its_sliders_as_drawn() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        &format!(
            r#"
{SLIDER_GEOMETRY}
local s = require("lib.settings_window").current()
eq(s.selected, "general")
local labels = page_labels(s)
local show = labels["show delay"]
expect(show ~= nil, "the first row has its label")
eq(show.x, 0, "at the content's left") eq(show.y, 16 * P, "at the row's y + 2")
eq(show.colour, theme_lib.colour("text"), "in the text colour")
expect(show.width <= 84, "within the 84-pixel label width")
expect(labels["lock"] ~= nil and labels["lock timer"] ~= nil, "the other two rows keep theirs")
eq(labels["lock"].x, 0) eq(labels["lock"].y, 36 * P)
eq(labels["lock timer"].x, 0)
local delay_y = check_slider(s, labels, "show delay")
eq(scene.quads[s.controls["show delay"].knob].y, 18 * P, "the first row is at 14: its knob from 18")
eq(scene.quads[s.controls["show delay"].track].y, 21 * P, "and its track at 21")
check_slider(s, labels, "lock timer")
mark_settings()
"#
        ),
        r#"
local s = require("lib.settings_window").current()
eq(s.controls["show delay"].value, 1.0, "a press on the drawn track sets the value")
eq(fixture.calls[#fixture.calls][2], "ui.tooltips.delay")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_slider_mid_show delay");
    rig.opened();
}

#[test]
fn the_map_tab_places_its_sliders_as_drawn() {
    let mut rig = settings_rig(&[
        r#"expect(not menu_button("settings").inactive)"#,
        r"mark_settings()",
        &format!(
            r#"
{SLIDER_GEOMETRY}
local s = require("lib.settings_window").current()
eq(s.selected, "map")
local labels = page_labels(s)
for index, name in ipairs({{"pan speed", "zoom speed", "scroll step"}}) do
  local row_y = check_slider(s, labels, name) - 2 * P
  eq(row_y, (index - 1) * 20 * P, name .. ": rows are 20 apart from 0")
end
mark_settings()
"#
        ),
        r#"
local s = require("lib.settings_window").current()
eq(s.controls["pan speed"].value, 17, "a press on the drawn track sets the value")
eq(fixture.calls[#fixture.calls][2], "map.pan_pixels_per_frame")
"#,
    ]);
    rig.opened();
    click_marked(&mut rig, "settings");
    rig.opened();
    click_marked(&mut rig, "settings_tab_map");
    rig.opened();
    click_marked(&mut rig, "settings_slider_mid_pan speed");
    rig.opened();
}
