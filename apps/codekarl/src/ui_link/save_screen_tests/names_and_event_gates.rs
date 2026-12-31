//! Generated save names and same-update pointer-gate serialization tests.

use super::*;

// ---- The generated name ----

#[test]
fn the_generated_name_is_the_scenario_and_the_date_regenerated_on_opening_and_after_a_save_never_over_48_characters()
 {
    let mut rig = save_rig(
        "save_lib.set_time({year = 771, month = 3, day = 3})\nmenu.open(VIEW)\nmark_buttons()",
        &[
            r#"
open_screen()
eq(field_text(), "ireland 768, 3 Mar 771", "the scenario's id with _ as spaces, a comma and the in-game date as the game shows it")
save_lib.set_time({year = 771, month = 3, day = 4})
eq(field_text(), "ireland 768, 3 Mar 771", "the field is not touched when the date changes")
the_screen().field:set("ireland 768, 3 Mar 771")
mark_screen()
"#,
            r#"
eq(calls(), "saves|save ireland 768, 3 Mar 771|saves", "new save saved under the field's name")
eq(field_text(), "ireland 768, 4 Mar 771", "a fresh generated name after the save")
save_lib.close()
save_lib.set_time({year = 772, month = 12, day = 25})
open_screen()
eq(field_text(), "ireland 768, 25 Dec 772", "generated again whenever the screen opens")
-- the 48-character budget
local function name_for(id, time)
  save_lib.close()
  SCENARIO = id
  save_lib.set_time(time)
  open_screen()
  return field_text()
end
local long = string.rep("a", 48)
local name = name_for(long, {year = 771, month = 3, day = 3})
eq(name, string.rep("a", 37) .. ", 3 Mar 771", "an id of 48 characters in the year 771: 37 of it, the comma and the date")
eq(#name, 48, "48 characters")
name = name_for(long, {year = 9999, month = 12, day = 31})
eq(name, string.rep("a", 35) .. ", 31 Dec 9999", "the date is kept whole, at most 11 characters")
eq(#name, 48)
name = name_for(string.rep("a", 36) .. "_" .. string.rep("b", 11), {year = 771, month = 3, day = 3})
eq(name, string.rep("a", 36) .. ", 3 Mar 771", "a cut part that ends in a space loses it: no space before the comma")
eq(#name, 47)
name = name_for("ireland_768", {year = 771, month = 3, day = 3})
eq(name, "ireland 768, 3 Mar 771", "a short id is whole")
eq(save_lib.generated_name("ireland_768", nil), "ireland 768", "with no date known yet, the scenario's part alone")
eq(save_lib.generated_name(string.rep("a", 48), nil), string.rep("a", 48))
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "new_save");
    rig.opened(); // 2
}

// ---- Later events of the same update ----

/// The Lua that lets the typing library run and notes when text input is turned on, as the name field's tests need.
const TYPING: &str = r#"
typing_lib = require("lib.typing")
local real_set_text_input = window.set_text_input
window.set_text_input = function(on)
  local generation = real_set_text_input(on)
  note("input " .. tostring(on) .. " " .. generation)
  return generation
end
local base_frame = on_frame
function on_frame(update) typing_lib.dispatch(update) base_frame(update) end
"#;

/// Presses and releases each named mark in turn, all in ONE input update, as a fast player's clicks arrive together.
fn click_together(rig: &mut Rig, names: &[&str]) {
    let mut events = Vec::new();
    for name in names {
        let (x, y) = point(rig, name);
        events.push(PointerEvent::Down(points(x, y)));
        events.push(PointerEvent::Up(points(x, y)));
    }
    rig.feed(&events);
    frame(rig);
}

#[test]
fn a_press_on_the_name_field_in_the_same_update_as_load_starts_no_editor_and_typing_changes_nothing()
 {
    let mut rig = save_rig(
        &format!("{TYPING}\n{LOAD_SAVES}\nsave_lib.set_time({{year = 771, month = 3, day = 3}})"),
        &[
            r"open_screen() GENERATED = field_text() mark_screen()",
            r"mark_screen() CALLS = {}",
            r"
eq(calls(), 'guarded a.cksave', 'the load was sent, once, before the later events')
local s = the_screen()
expect(s.busy ~= nil, 'and the screen waits')
expect(not s.field:editing(), 'the field press that followed in the same update started no editor')
eq(field_text(), GENERATED)
",
            r"
expect(not the_screen().field:editing(), 'no editor while the load is unanswered')
eq(field_text(), GENERATED, 'typed text changed nothing')
eq(calls(), 'guarded a.cksave')
answer('a.cksave', {ok = false, reason = 'other'})
mark_screen()
",
            r"expect(the_screen().field:editing(), 'once the answer has come a press on the field edits it again')",
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    click_together(&mut rig, &["btn_load", "field"]);
    rig.opened(); // 3
    update(&mut rig, &[TypedEntry::Char('x')], &[]);
    rig.opened(); // 4
    start(&mut rig, "field");
    rig.opened(); // 5
}

#[test]
fn a_press_on_x_in_the_same_update_as_load_does_not_overtake_it() {
    let mut rig = save_rig(
        LOAD_SAVES,
        &[
            r"open_screen() mark_screen()",
            r"mark_screen() CALLS = {}",
            r"
eq(calls(), 'guarded a.cksave', 'one guarded load is sent: the later close did not overtake it')
local s = the_screen()
expect(s ~= nil and not s.window.closed and s.busy ~= nil, 'and the screen is open and waiting')
expect(menu.is_open())
answer('a.cksave', {ok = false, reason = 'other'})
mark_screen()
",
            r"expect(the_screen() == nil, 'x closes the screen once the answer has come')",
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    click_together(&mut rig, &["btn_load", "x"]);
    rig.opened(); // 3
    press(&mut rig, "x");
    rig.opened(); // 4
}

#[test]
fn the_other_buttons_hold_a_later_press_of_the_same_update_until_their_action_has_run() {
    let mut rig = save_rig(
        &format!(
            "{TYPING}\n{QUESTION}\n{LOAD_SAVES}\nsave_lib.set_time({{year = 771, month = 3, day = 3}})"
        ),
        &[
            r"open_screen() mark_screen()",
            r"mark_screen()",
            r"
local s = the_screen()
expect(s.question ~= nil, 'save asks')
expect(not s.field:editing(), 'a field press in the same update started no editor behind the question')
mark_screen()
",
            r"expect(the_screen().question == nil) mark_screen()",
            r"
local s = the_screen()
expect(s ~= nil and not s.window.closed, 'x in the same update as new save closed nothing')
eq(calls(), 'saves|save ireland 768, 3 Mar 771|saves', 'the new save was made')
expect(s.question == nil)
",
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    click_together(&mut rig, &["btn_save", "field"]);
    rig.opened(); // 3
    press(&mut rig, "q_cancel");
    rig.opened(); // 4
    click_together(&mut rig, &["new_save", "x"]);
    rig.opened(); // 5
}

#[test]
fn the_pointer_gate_swallows_keyed_events_while_it_says_so_and_changes_nothing_when_unset() {
    let mut rig = menu_rig(
        r"
new_window(120, 60)
clicks = 0
go = button.new{x = 0, y = 0, text = 'go', group = W.content, owner = W, on_click = function() clicks = clicks + 1 end}
function mark_go()
  local x, y, w, h = hit_rect(go.key)
  mark('go', x + w / 2, y + h / 2)
end
",
        &[
            r"mark_go() eq(clicks, 0)",
            r"eq(clicks, 1, 'with no gate a click reaches its button') pointer_lib.set_gate(function(key) return key == go.key end)",
            r"eq(clicks, 1, 'a gate that returns true for the key swallows the click') pointer_lib.set_gate(function() return false end)",
            r"eq(clicks, 2, 'a gate that returns false changes nothing') pointer_lib.set_gate(nil)",
            r"eq(clicks, 3, 'with the gate cleared clicks reach the button again')",
        ],
    );
    rig.opened();
    for _ in 0..4 {
        press(&mut rig, "go");
        rig.opened();
    }
}
