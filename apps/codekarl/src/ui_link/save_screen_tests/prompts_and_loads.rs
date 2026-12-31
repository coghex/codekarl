//! Confirmation prompts, guarded loads, pending lockouts, refusals, and name-field tests.

use super::*;

#[test]
fn save_and_delete_ask_first_and_cancel_and_escape_send_nothing_while_the_screen_behind_does_not_respond()
 {
    let mut rig = save_rig(
        &format!(
            "{QUESTION}\nadd(entry('a.cksave', 'alpha', {{written = now_utc(-100)}}), entry('b.cksave', 'bravo', {{written = now_utc(-200)}}))\nmenu.open(VIEW)\nmark_buttons()"
        ),
        &[
            r"open_screen() mark_screen() CALLS = {}",
            // 2: card alpha chosen
            r#"eq(the_screen().chosen, "a.cksave") mark_screen()"#,
            // 3: "save" asked
            r#"
local s = the_screen()
expect(has_question(), "save asks")
eq(s.question.window.title, "Overwrite this save?")
eq(question_lines(), '"alpha" will be replaced / by the game as it is now.')
eq(question_buttons(), "cancel,overwrite")
eq(calls(), "", "nothing is sent yet")
eq(windows.top(), s.question.window, "the question is above the screen")
mark_screen()
"#,
            // 4: pressed the card behind, "x" behind
            r#"
expect(has_question(), "still open") eq(the_screen().chosen, "a.cksave", "the card behind did not respond")
mark_screen()
"#,
            r#"
expect(has_question(), "x behind did not respond") expect(not the_screen().window.closed)
mark_screen()
"#,
            // 6: cancel
            r#"
expect(not has_question(), "cancel closed the question") eq(calls(), "", "and sent nothing")
expect(not the_screen().window.closed, "the screen is still open")
mark_screen()
"#,
            // 7: asks again, then Escape (done in Rust before this step)
            r#"
expect(has_question(), "save asks again")
"#,
            r#"
expect(not has_question(), "Escape is cancel") eq(calls(), "", "and sends nothing")
expect(not the_screen().window.closed, "and the screen is open: Escape closed the question only")
mark_screen()
"#,
            // 9: overwrite
            r"expect(has_question()) mark_screen()",
            r#"
eq(calls(), "over a.cksave|saves", "overwrite saved over that file and listed again")
expect(not has_question())
eq(the_screen().chosen, nil, "nothing is chosen after a save")
eq(order(), "a.cksave,b.cksave", "the saved one is first in the default order")
CALLS = {}
mark_screen()
"#,
            // 11: choose bravo, delete asks
            r#"eq(the_screen().chosen, "b.cksave") mark_screen()"#,
            r#"
local s = the_screen()
eq(s.question.window.title, "Delete this save?")
eq(question_lines(), '"bravo" will be deleted. / This cannot be undone.')
eq(question_buttons(), "cancel,delete")
eq(calls(), "", "delete asked first")
mark_screen()
"#,
            r#"
expect(not has_question()) eq(calls(), "", "cancel sent nothing")
eq(the_screen().chosen, "b.cksave", "the choice stays")
mark_screen()
"#,
            r#"expect(has_question(), "delete asks again") mark_screen()"#,
            r#"
eq(calls(), "delete b.cksave|saves", "delete removes that file and lists again")
eq(order(), "a.cksave", "its card goes")
eq(the_screen().chosen, nil, "and nothing is chosen")
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    press(&mut rig, "btn_save");
    rig.opened(); // 3
    press(&mut rig, "card2");
    rig.opened(); // 4
    press(&mut rig, "x");
    rig.opened(); // 5
    press(&mut rig, "q_cancel");
    rig.opened(); // 6
    press(&mut rig, "btn_save");
    rig.opened(); // 7
    assert!(rig.escape(), "Escape closes the question and declines");
    rig.opened(); // 8
    press(&mut rig, "btn_save");
    rig.opened(); // 9
    press(&mut rig, "q_overwrite");
    rig.opened(); // 10
    press(&mut rig, "card2");
    rig.opened(); // 11
    press(&mut rig, "btn_delete");
    rig.opened(); // 12
    press(&mut rig, "q_cancel");
    rig.opened(); // 13
    press(&mut rig, "btn_delete");
    rig.opened(); // 14
    press(&mut rig, "q_delete");
    rig.opened(); // 15
}

// ---- Loading ----

pub(super) const LOAD_SAVES: &str = "add(entry('a.cksave', 'alpha', {written = now_utc(-100)}), entry('b.cksave', 'bravo', {written = now_utc(-200)}))\nmenu.open(VIEW)\nmark_buttons()";

#[test]
fn every_press_of_load_sends_one_guarded_load_and_the_games_unsaved_answer_opens_the_question() {
    let mut rig = save_rig(
        &format!("{QUESTION}\n{LOAD_SAVES}"),
        &[
            r"open_screen() mark_screen() CALLS = {}",
            // 2: chose alpha
            r"mark_screen()",
            // 3: load pressed: one guarded load, no plain load
            r#"
eq(calls(), "guarded a.cksave", "a press of load sends the guarded load and nothing else")
expect(the_screen().busy ~= nil, "and waits for the answer")
expect(not has_question(), "nothing is asked yet")
answer("a.cksave", {ok = false, reason = "unsaved"})
local s = the_screen()
expect(has_question(), "answered unsaved, the question opens")
eq(s.question.window.title, "Load this save?")
eq(question_lines(), "The game has unsaved changes. / They will be discarded.")
eq(question_buttons(), "cancel,load")
eq(refusal_text(), nil, "that answer is not a refusal and shows no line")
expect(s.busy == nil, "the screen responds again")
eq(calls(), "guarded a.cksave", "no plain load yet")
mark_screen()
"#,
            // 4: cancel
            r#"
expect(not has_question()) eq(calls(), "guarded a.cksave", "cancel sends nothing")
expect(not the_screen().window.closed and menu.is_open(), "the screen and the menu stay")
mark_screen()
"#,
            // 5: pressed load again, after a game_time came in
            r#"
eq(calls(), "guarded a.cksave|guarded a.cksave", "each press sends one guarded load")
answer("a.cksave", {ok = false, reason = "unsaved"})
expect(has_question(), "the question opens again")
mark_screen()
"#,
            // 6: Escape (in Rust) cancelled it
            r#"
expect(not has_question(), "Escape is cancel") eq(calls(), "guarded a.cksave|guarded a.cksave", "and sends nothing")
mark_screen()
"#,
            // 7: pressed load a third time
            r#"
answer("a.cksave", {ok = false, reason = "unsaved"})
mark_screen()
"#,
            // 8: the question's load: the plain load for the same file
            r#"
eq(calls(), "guarded a.cksave|guarded a.cksave|guarded a.cksave|load a.cksave", "the question's load sends the plain load for the same file")
expect(the_screen() == nil, "the screen closed")
expect(not menu.is_open(), "and the menu")
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    press(&mut rig, "btn_load");
    rig.opened(); // 3
    press(&mut rig, "q_cancel");
    rig.opened(); // 4
    // A `game_time` arrives between the presses: the screen asks nothing of it.
    rig.deliver_game_time(&crate::readout_tests::snapshot(3, 2, None));
    frame(&mut rig); // the helper's frames are another size: the view is 800 by 600 again, the window where it was
    press(&mut rig, "btn_load");
    rig.opened(); // 5
    assert!(rig.escape(), "Escape cancels the question");
    rig.opened(); // 6
    press(&mut rig, "btn_load");
    rig.opened(); // 7
    press(&mut rig, "q_load");
    rig.opened(); // 8
    assert!(
        !rig.controls.keys_blocked(),
        "the menu closed: the game's keys are unblocked"
    );
}

#[test]
fn a_guarded_load_answered_with_success_closes_the_screen_and_the_menu_with_no_question() {
    let mut rig = save_rig(
        LOAD_SAVES,
        &[
            r"open_screen() mark_screen() CALLS = {}",
            r"mark_screen()",
            r#"
eq(calls(), "guarded a.cksave")
answer("a.cksave", {ok = true})
expect(the_screen() == nil, "the screen closed")
expect(not menu.is_open(), "and the menu, as return does")
eq(calls(), "guarded a.cksave", "nothing was asked and no plain load was sent")
eq(count_hits("window_frame_"), 0, "no window is left")
"#,
        ],
    );
    rig.opened();
    press(&mut rig, "card1");
    rig.opened();
    assert!(rig.controls.keys_blocked());
    press(&mut rig, "btn_load");
    rig.opened();
    assert!(!rig.controls.keys_blocked(), "the keys are unblocked");
}

#[test]
fn another_refusal_of_either_load_shows_the_refusal_line_and_the_screen_stays() {
    let mut rig = save_rig(
        &format!("{QUESTION}\n{LOAD_SAVES}"),
        &[
            r"open_screen() mark_screen()",
            r"mark_screen()",
            r#"
answer("a.cksave", {ok = false, reason = "the save is damaged"})
expect(not has_question(), "no question for another refusal")
eq(refusal_text(), "load failed: the save is damaged", "the line says what failed")
expect(the_screen().busy == nil and not the_screen().window.closed and menu.is_open(), "the screen stays")
eq(the_screen().refusal_line.test_runs[1].colour, theme_lib.colour("over_limit"), "in the over_limit colour")
mark_screen()
"#,
            // 4: pressed load again: the line goes with the next action; unsaved this time, and the plain load refused
            r#"
eq(refusal_text(), nil, "the next action takes the line away")
REFUSE.load = "no such file"
answer("a.cksave", {ok = false, reason = "unsaved"})
mark_screen()
"#,
            r#"
eq(refusal_text(), "load failed: no such file", "the plain load's refusal is shown too")
expect(not has_question() and not the_screen().window.closed, "the screen stays")
"#,
        ],
    );
    rig.opened();
    press(&mut rig, "card1");
    rig.opened();
    press(&mut rig, "btn_load");
    rig.opened();
    press(&mut rig, "btn_load");
    rig.opened();
    press(&mut rig, "q_load");
    rig.opened();
}

// ---- Until a load is answered ----

#[test]
fn from_a_load_press_until_its_answer_nothing_on_the_screen_responds_x_and_escape_included() {
    let mut rig = save_rig(
        LOAD_SAVES,
        &[
            r"open_screen() mark_screen()",
            r"CALLS = {} mark_screen()",
            // 3: load pressed: busy; marks for the presses that follow
            r#"
eq(calls(), "guarded a.cksave")
expect(the_screen().busy ~= nil)
mark_screen()
"#,
            // 4: after the presses and Escape
            r#"
eq(calls(), "guarded a.cksave", "a second press of load, a press on another card, on new save and on x sent nothing")
local s = the_screen()
expect(s ~= nil and not s.window.closed, "x and Escape did not close the screen") expect(menu.is_open())
eq(s.chosen, "a.cksave", "the choice did not move")
expect(s.question == nil and s.busy ~= nil, "still waiting")
answer("a.cksave", {ok = false, reason = "other"})
expect(s.busy == nil, "the answer ended the wait")
eq(refusal_text(), "load failed: other")
answer("a.cksave", {ok = false, reason = "again"})
eq(refusal_text(), "load failed: other", "a second answer, with nothing awaited, is ignored")
mark_screen()
"#,
            // 5: the screen responds again
            r#"
eq(the_screen().chosen, "b.cksave", "a press on another card works again")
mark_screen()
"#,
            r#"
eq(calls(), "guarded a.cksave|save ireland 768|saves", "new save works again (a new save under the generated name, then listed)")
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    press(&mut rig, "btn_load");
    rig.opened(); // 3
    for name in ["btn_load", "card2", "new_save", "x", "filter", "field"] {
        let at = point(&rig, name);
        let key = rig.key_at(at.0, at.1).expect("a key under the point");
        assert!(
            key.starts_with("save_shield_"),
            "{name}: the shield takes the press, not {key}"
        );
        click_at(&mut rig, at);
    }
    assert!(
        rig.escape(),
        "Escape declines and closes nothing while a load is unanswered"
    );
    rig.opened(); // 4
    press(&mut rig, "card2");
    rig.opened(); // 5
    press(&mut rig, "new_save");
    rig.opened(); // 6
}

// ---- Refusals ----

#[test]
fn a_refused_save_or_delete_keeps_the_screen_and_says_what_failed_until_the_next_action() {
    let mut rig = save_rig(
        &format!(
            "{QUESTION}\nadd(entry('a.cksave', 'alpha', {{written = now_utc(-100)}}))\nsave_lib.set_time({{year = 771, month = 3, day = 3}})\nmenu.open(VIEW)\nmark_buttons()"
        ),
        &[
            r#"open_screen() the_screen().field:set("mine") REFUSE.save = "disk full" mark_screen()"#,
            // 2: new save refused
            r#"
eq(refusal_text(), "save failed: disk full", "the line says what failed")
eq(the_screen().refusal_line.test_runs[1].colour, theme_lib.colour("over_limit"), "in over_limit")
eq(field_text(), "mine", "the field keeps the name")
eq(order(), "a.cksave", "the list is as it was")
eq(the_screen().cards_top, 45 * P, "the cards make room for both lines")
REFUSE.save = nil
mark_screen()
"#,
            // 3: new save works; the line goes
            r#"
eq(refusal_text(), nil, "the next action takes the line away")
eq(the_screen().cards_top, 32 * P, "the cards come back up")
eq(order(), "zz-new-1.cksave,a.cksave", "the saved one is first in the default order")
expect(field_text() ~= "mine" and field_text() ~= "", "the name field got a fresh generated name")
eq(#STORE, 2)
mark_screen()
"#,
            // 4: choose the new one, delete it, refused
            r#"eq(the_screen().chosen, "zz-new-1.cksave") REFUSE.delete = "in use" mark_screen()"#,
            r"expect(has_question()) mark_screen()",
            r#"
eq(refusal_text(), "delete failed: in use", "a refused delete says so")
eq(order(), "zz-new-1.cksave,a.cksave", "its card stays")
REFUSE.delete = nil
REFUSE.over = "read only"
mark_screen()
"#,
            // 7: save over, refused
            r"expect(has_question()) mark_screen()",
            r#"
eq(refusal_text(), "save failed: read only")
eq(order(), "zz-new-1.cksave,a.cksave")
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "new_save");
    rig.opened(); // 2
    press(&mut rig, "new_save");
    rig.opened(); // 3
    press(&mut rig, "card1");
    rig.opened(); // 4
    press(&mut rig, "btn_delete");
    rig.opened(); // 5
    press(&mut rig, "q_delete");
    rig.opened(); // 6
    press(&mut rig, "btn_save");
    rig.opened(); // 7
    press(&mut rig, "q_overwrite");
    rig.opened(); // 8
}

#[test]
fn a_listing_that_fails_shows_the_refusal_and_no_cards() {
    let mut rig = save_rig(
        "add(entry('a.cksave', 'alpha'))\nREFUSE.saves = 'no saves directory'\nmenu.open(VIEW)\nmark_buttons()",
        &[r#"
open_screen()
eq(refusal_text(), "cannot list the saves: no saves directory")
eq(order(), "", "no cards")
expect(not the_screen().window.closed, "the screen opens all the same")
"#],
    );
    rig.opened();
}

// ---- The two library changes ----

#[test]
fn a_card_view_that_raises_its_hits_puts_its_buttons_above_the_cards_own_region_and_other_items_are_unchanged()
 {
    let mut rig = menu_rig(
        r#"
cards_lib = require("lib.cards")
new_window(200, 120)
clicked = {}
raising = button.new -- keeps the library's own function in view for the test below
local function item(label, raise)
  return {height = 30, on_click = function() clicked[#clicked + 1] = "card " .. label end, draw = function(group, x, y)
    local b = button.new{x = x + 4 * P, y = y + 6 * P, text = label, group = group, owner = W, on_click = function() clicked[#clicked + 1] = "button " .. label end}
    BUTTONS[label] = b
    local view = {destroy = function() b:destroy() end}
    if raise then view.raise_hits = function() b:raise_hit() end end
    return view
  end}
end
BUTTONS = {}
stack = cards_lib.new{window = W, x = 0, y = 0, width = 200 * P, height = 120 * P, gap = 3, items = {item("raised", true), item("plain", false)}}
function mark_items()
  for label, b in pairs(BUTTONS) do
    local x, y, w, h = hit_rect(b.key)
    mark("button_" .. label, x + w / 2, y + h / 2)
    mark("key_" .. label, 0, 0)
  end
  for key in pairs(stack.item_keys) do
    local x, y, w = hit_rect(key)
    mark("card_" .. key:match("_(%d+)$"), x + w - 4, y + 4)
  end
end
"#,
        &[
            r"mark_items()",
            r#"eq(table.concat(clicked, ","), "button raised", "the raising view's button took the press")
mark_items()"#,
            r#"eq(table.concat(clicked, ","), "button raised,card plain", "a view with no raise_hits is as before: the card's region is above its button")
mark_items()"#,
            r#"eq(table.concat(clicked, ","), "button raised,card plain,card raised", "the card's own region still takes a press beside the button")
stack:set_pos(0)
stack:set_items({item("raised", true), item("plain", false)}, 3)
mark_items()"#,
            r#"eq(table.concat(clicked, ","), "button raised,card plain,card raised,button raised", "after the stack is drawn again the button is still above")"#,
        ],
    );
    rig.opened();
    press(&mut rig, "button_raised");
    rig.opened();
    press(&mut rig, "button_plain");
    rig.opened();
    press(&mut rig, "card_1");
    rig.opened();
    press(&mut rig, "button_raised");
    rig.opened();
}

#[test]
fn a_window_with_keep_open_ignores_escape_while_it_says_so_and_closes_when_it_does_not() {
    let mut rig = menu_rig(
        r#"
KEEP = true
K = windows.new{title = "keeper", kind = "window", modal = false, content_width = 100 * P, content_height = 40 * P, keep_open = function() return KEEP end}
other = windows.new{title = "ordinary", kind = "window", content_width = 100 * P, content_height = 40 * P, x = 300, y = 300}
windows.top():raise()
K:raise()
"#,
        &[
            r#"eq(windows.top(), K, "the keeper is the top window") expect(not K.closed)"#,
            r#"expect(not K.closed, "Escape did nothing while keep_open says so") eq(windows.top(), K)
KEEP = false"#,
            r#"expect(K.closed, "Escape closed it once it does not keep itself open") eq(windows.top(), other, "and the next window is the top")"#,
            r#"expect(other.closed, "an ordinary window (no keep_open) closes as before")"#,
        ],
    );
    rig.opened();
    assert!(rig.escape(), "Escape declines");
    rig.opened();
    assert!(rig.escape(), "Escape declines");
    rig.opened();
    assert!(rig.escape(), "Escape declines");
    rig.opened();
}

// ---- The name field ----

#[test]
fn an_applied_empty_name_puts_the_generated_one_back_and_typed_text_is_kept() {
    let mut rig = save_rig(
        r#"
typing_lib = require("lib.typing")
local real_set_text_input = window.set_text_input
window.set_text_input = function(on)
  local generation = real_set_text_input(on)
  note("input " .. tostring(on) .. " " .. generation)
  return generation
end
local base_frame = on_frame
function on_frame(update) typing_lib.dispatch(update) base_frame(update) end
add(entry("a.cksave", "alpha"))
save_lib.set_time({year = 771, month = 3, day = 3})
menu.open(VIEW)
mark_buttons()
"#,
        &[
            r#"open_screen() GENERATED = field_text() expect(GENERATED ~= "", "the field opens with a generated name") mark_screen()"#,
            r#"expect(the_screen().field:editing(), "a press on the field edits it") eq(field_text(), GENERATED)"#,
            r#"eq(the_screen().field.position, 0, "everything was taken away") expect(the_screen().field:editing())"#,
            r#"
expect(not the_screen().field:editing(), "Enter applied the empty text")
eq(field_text(), GENERATED, "an applied empty name puts the generated one back")
mark_screen()
"#,
            r"expect(the_screen().field:editing())",
            r#"
expect(not the_screen().field:editing())
eq(field_text(), "mine", "typed text is kept")
"#,
        ],
    );
    rig.opened(); // 1
    start(&mut rig, "field");
    rig.opened(); // 2
    update(&mut rig, &[TypedEntry::Backspace; 48], &[]);
    rig.opened(); // 3
    update(&mut rig, &[TypedEntry::Enter], &[]);
    rig.opened(); // 4
    start(&mut rig, "field");
    update(&mut rig, &[TypedEntry::Backspace; 48], &[]);
    for entry in "mine".chars() {
        update(&mut rig, &[TypedEntry::Char(entry)], &[]);
    }
    rig.opened(); // 5
    update(&mut rig, &[TypedEntry::Enter], &[]);
    rig.opened(); // 6
}
