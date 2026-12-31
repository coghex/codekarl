//! Save/load screen opening, cards, list bar defaults, and new-save naming tests.

use super::*;

// ---- Opening and closing ----

#[test]
fn the_save_load_button_opens_one_screen_above_the_backdrop_and_x_and_escape_go_back_to_the_menu() {
    let mut rig = save_rig(
        "add(entry('a.cksave', 'alpha'))\nmenu.open(VIEW)\nmark_buttons()",
        &[
            // 1
            r#"
local b = menu_button("save / load")
expect(not b.inactive and not dim_look(b), "save / load is live")
expect(the_screen() == nil, "no screen yet")
open_screen()
local s = the_screen()
expect(s ~= nil and not s.window.closed, "the button opened the screen")
local w = s.window
eq(w.title, "Save / Load") eq(w.kind, "window")
expect(not w.draggable and not w.fixed and w.close_button ~= nil, "not draggable, with its close x")
local width, height = w:size()
eq(width, 400 * P, "400 UI pixels wide") eq(height, 300 * P, "and 300 high")
local x, y = w:position()
expect(math.abs(x + width / 2 - 400) <= P and math.abs(y + height / 2 - 300) <= P, "centred in the view")
expect(menu.is_open(), "the menu is still open under it")
eq(windows.top(), w, "the screen is the top window")
eq(count_hits("window_frame_"), 2, "the menu and the screen")
local content_width = w.content_width
local field_width, field_height = s.field:size()
local new_width = s.new_button:size()
eq(s.status_line.y, 0, "the saved status is at the top")
eq(line_text(s.status_line), "saved")
eq(s.field.y, 12 * P, "the name field shifts down to make room")
eq(field_width, content_width - new_width - 4 * P, "the name field is as wide as the content less the button and a 4-pixel gap")
eq(field_height, 15 * P) eq(s.new_button.x, content_width - new_width) eq(s.new_button.y, 12 * P)
local rule = scene.quads[s.rule]
eq(rule.y, 29 * P, "a line under them") eq(rule.h, P) eq(rule.w, content_width)
eq(rule.tint, theme_lib.kind("window").outline, "in the kind's outline")
eq(s.cards.y, 32 * P, "the cards start under the line")
eq(s.cards.y + s.cards.height + 19 * P, w.content_height, "and the list bar has the bottom 19 pixels")
menu_button("save / load").on_click()
eq(the_screen().window, w, "a second press raises the same screen")
eq(count_hits("window_frame_"), 2, "at most one")
mark_screen()
"#,
            // 2
            r#"
expect(the_screen() == nil, "x closed the screen")
expect(menu.is_open(), "back to the menu, still open")
expect(menu_button("save / load") ~= nil)
open_screen()
expect(the_screen() ~= nil, "it opens again")
"#,
            // 3
            r#"
expect(the_screen() == nil, "Escape closed the screen")
expect(menu.is_open(), "and left the menu")
"#,
        ],
    );
    rig.opened();
    let x = point(&rig, "x");
    click_at(&mut rig, x);
    rig.opened();
    assert!(rig.escape(), "Escape closes the screen and declines");
    rig.opened();
    assert!(
        rig.controls.keys_blocked(),
        "the game's keys stay blocked while the menu is open"
    );
    assert!(rig.escape(), "the next Escape closes the menu");
    assert!(!rig.controls.keys_blocked());
}

// ---- Cards ----

/// Local noon `days_ago` days back as a UTC RFC 3339 time, and the date and clock the screen should show for it.
const NOON: &str = r#"
function noon(days_ago, hour)
  local t = os.date("*t")
  t.hour, t.min, t.sec = hour or 12, 0, 0
  local epoch = os.time(t) - days_ago * 86400
  return os.date("!%Y-%m-%dT%H:%M:%SZ", epoch), os.date("*t", epoch)
end
MONTHS = {"Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"}
"#;

#[test]
fn a_card_shows_the_name_the_in_game_date_and_the_time_written_in_local_time() {
    let mut rig = save_rig(
        &format!(
            r#"{NOON}
local today = noon(0)
local yesterday = noon(1)
local older, when = noon(5)
OLDER = string.format("%d %s %d", when.day, MONTHS[when.month], when.year)
add(entry("a.cksave", "alpha", {{written = today}}),
  entry("b.cksave", "bravo", {{written = yesterday, date = "28 Feb 771"}}),
  entry("c.cksave", "charlie", {{written = older, date = "1 Jan 770"}}),
  entry("d.cksave", "delta", {{written = false}}),
  entry("e.cksave", "echo", {{written = noon(0, 11), date = false}}),
  entry("quicksave.cksave", "quicksave", {{written = noon(0, 10)}}))
menu.open(VIEW)
mark_buttons()
"#
        ),
        &[r#"
open_screen()
eq(order(), "a.cksave,e.cksave,quicksave.cksave,b.cksave,c.cksave,d.cksave", "newest written first, none written last")
local alpha = card_lines(1)
eq(alpha.name, "alpha") eq(alpha.left, "3 Mar 771") eq(alpha.right, "today 12:00", "today, local time")
eq(alpha.name_colour, theme_lib.colour("text"), "the name in text") eq(alpha.left_colour, theme_lib.colour("dim"), "the date in dim")
local echo = card_lines(2)
eq(echo.name, "echo") eq(echo.left, nil, "a save with no in-game date leaves that part empty") eq(echo.right, "today 11:00")
local quick = card_lines(3)
eq(quick.name, "quicksave", "named by its file name when the header has none") eq(quick.right, "today 10:00")
local bravo = card_lines(4)
eq(bravo.left, "28 Feb 771") eq(bravo.right, "yesterday 12:00")
eq(card_lines(5).right, OLDER, "an older save shows D Mon YYYY")
local delta = card_lines(6)
eq(delta.name, "delta") eq(delta.left, "3 Mar 771") eq(delta.right, nil, "a save with no time written shows none")
local kind = theme_lib.kind("window")
eq(card_frame(1).fill, theme_lib.colour("body"), "body fill") eq(card_frame(1).line, kind.outline, "outline")
eq(card_frame(1).cut, 3, "a cut-3 frame")
local cards = the_screen().cards
eq(cards.tops[2] - cards.tops[1], 28 * P + 3 * P, "3 UI pixels between cards")
"#],
    );
    rig.opened();
}

#[test]
fn a_card_that_cannot_load_is_greyed_with_its_reason_and_a_click_chooses_one_card_at_a_time() {
    let mut rig = save_rig(
        r#"
add(entry("a.cksave", "alpha"),
  entry("b.cksave", "bravo", {fit = "version", this_build = "no"}),
  entry("c.cksave", "charlie", {fit = "content", this_build = "no"}),
  entry("d.cksave", "delta", {fit = "unreadable", this_build = "unknown", written = false, date = false}))
menu.open(VIEW)
mark_buttons()
"#,
        &[
            // 1: the filter hides the three
            r#"
open_screen()
eq(order(), "a.cksave", "opens showing this version only")
the_screen().bar:clear()
eq(order(), "a.cksave,b.cksave,c.cksave,d.cksave", "all shows the greyed saves (alphabetical: none has a time but alpha's)")
local kind = theme_lib.kind("window")
eq(card_frame(1).line, kind.outline)
for index, reason in ipairs({"made by another version: cannot load", "made with other game data: cannot load", "cannot be read"}) do
  local lines = card_lines(index + 1)
  eq(lines.name_colour, theme_lib.colour("dim"), "a greyed card's name is dim")
  eq(lines.left, reason)
  eq(card_frame(index + 1).line, theme_lib.colour("track"), "its outline is track")
end
eq(card_lines(4).name, "delta", "an unreadable save is named by its file name or its header's name")
for index = 1, 4 do expect(the_screen().cards.views[index].buttons == nil or next(the_screen().cards.views[index].buttons) == nil, "no buttons yet") end
eq(the_screen().chosen, nil, "nothing is chosen")
mark_screen()
"#,
            // 2: chose alpha
            r#"
local s = the_screen()
eq(s.chosen, "a.cksave", "a click chose it")
eq(card_frame(1).line, theme_lib.kind("window").hot, "its outline is hot")
local labels = {}
for label in pairs(s.cards.views[1].buttons) do labels[#labels + 1] = label end
table.sort(labels)
eq(table.concat(labels, ","), "delete,load,save", "load, save and delete")
eq(s.cards.items[1].height, 47, "the chosen card is taller")
mark_screen()
"#,
            // 3: chose bravo (another version)
            r#"
local s = the_screen()
eq(s.chosen, "b.cksave", "another card moves the choice")
eq(card_frame(1).line, theme_lib.kind("window").outline, "the first is no longer hot")
eq(card_frame(2).line, theme_lib.kind("window").hot, "the greyed card is hot too")
local labels = {}
for label in pairs(s.cards.views[2].buttons) do labels[#labels + 1] = label end
eq(table.concat(labels, ","), "delete", "only delete for a save that cannot load")
mark_screen()
"#,
            // 4: clicked bravo again
            r#"
eq(the_screen().chosen, "b.cksave", "clicking the chosen card again keeps it chosen")
eq(calls(), "saves", "nothing but the listing has been asked of the game")
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "card1");
    rig.opened(); // 2
    press(&mut rig, "card2");
    rig.opened(); // 3
    press(&mut rig, "card2");
    rig.opened(); // 4
}

// ---- The list bar ----

#[test]
fn the_list_bar_starts_with_this_version_ticked_and_sorts_with_saves_lacking_a_value_last() {
    let mut rig = save_rig(
        r#"
add(entry("a.cksave", "alpha", {written = now_utc(-100)}),
  entry("b.cksave", "bravo", {written = now_utc(-300), date = "28 Feb 771"}),
  entry("c.cksave", "charlie", {written = now_utc(-200), date = "1 Jan 770"}),
  entry("d.cksave", "delta", {written = now_utc(-400), date = false}),
  entry("e.cksave", "echo", {fit = "version", this_build = "no", written = false, date = "9 Sep 769"}),
  entry("f.cksave", "foxtrot", {fit = "unreadable", this_build = "unknown", written = false, date = false}),
  entry("g.cksave", "golf", {fit = "content", this_build = "no", written = now_utc(-500), date = "1 Jan 771"}))
menu.open(VIEW)
mark_buttons()
"#,
        &[r#"
open_screen()
local bar = the_screen().bar
expect(bar.ticked.version["this version"] == true and bar.ticks == 1, "this version starts ticked")
expect(bar.filter_button.selected, "the filter button shows a tick")
eq(count_text(), "4 of 7", "the count")
eq(order(), "a.cksave,c.cksave,b.cksave,d.cksave", "this version's saves, newest written first")
bar:clear()
eq(count_text(), "", "no box ticked: no count") eq(order(), "a.cksave,c.cksave,b.cksave,d.cksave,g.cksave,e.cksave,f.cksave", "all shows every save, greyed ones too")
bar:toggle(1, "other versions")
eq(order(), "g.cksave,e.cksave,f.cksave", "a save whose build is unknown counts as another version")
bar:clear()
bar:choose(1)
eq(order(), "a.cksave,b.cksave,c.cksave,d.cksave,e.cksave,f.cksave,g.cksave", "name, ascending first")
bar:choose(1)
eq(order(), "g.cksave,f.cksave,e.cksave,d.cksave,c.cksave,b.cksave,a.cksave", "a second press turns it round")
bar:choose(2)
eq(order(), "a.cksave,b.cksave,g.cksave,c.cksave,e.cksave,d.cksave,f.cksave", "in-game date, latest first, saves with no date last")
bar:choose(2)
eq(order(), "e.cksave,c.cksave,g.cksave,b.cksave,a.cksave,d.cksave,f.cksave", "turned round: no date still last")
bar:choose(3)
eq(order(), "a.cksave,c.cksave,b.cksave,d.cksave,g.cksave,e.cksave,f.cksave", "written, newest first, saves with no time last")
bar:choose(nil)
eq(order(), "a.cksave,c.cksave,b.cksave,d.cksave,g.cksave,e.cksave,f.cksave", "the default is newest written first")
"#],
    );
    rig.opened();
}

// ---- New save and the names ----

#[test]
fn new_save_makes_a_new_save_unless_a_listed_save_that_fits_has_the_name() {
    let mut rig = save_rig(
        r#"
add(entry("a.cksave", "alpha"),
  entry("b.cksave", "twin"), entry("c.cksave", "twin"),
  entry("d.cksave", "ghost", {fit = "version", this_build = "no"}),
  entry("e.cksave", "hidden", {this_build = "no"}))
save_lib.set_time({year = 771, month = 3, day = 3})
menu.open(VIEW)
mark_buttons()
function try(name)
  CALLS = {}
  the_screen().field:set(name)
  mark_screen()
end
function question_title() local s = the_screen() return s.question ~= nil and s.question.window.title or nil end
"#,
        &[
            r#"open_screen() try("fresh")"#,
            // 2: no save of the name: a new save was made
            r#"
eq(calls(), "save fresh|saves", "no save of that name: a new save, no question")
eq(question_title(), nil)
try("alpha")
"#,
            // 3: one that fits: asks
            r#"
eq(calls(), "", "nothing was sent yet") eq(question_title(), "Overwrite this save?", "it asks")
mark_screen()
"#,
            // 4: overwrite replaces that file
            r#"
eq(calls(), "over a.cksave|saves", "overwrite saves over that file, and the list is read again")
eq(question_title(), nil)
try("twin")
"#,
            // 5: two fit: the first by file name
            r#"
eq(question_title(), "Overwrite this save?")
mark_screen()
"#,
            r#"
eq(calls(), "over b.cksave|saves", "only the first file by name is replaced, not c.cksave")
try("ghost")
"#,
            // 7: one that cannot load: passed over
            r#"
eq(calls(), "save ghost|saves", "a save of that name that cannot load is passed over: a new save")
local count = 0
for _, e in ipairs(STORE) do if e.name == "ghost" then count = count + 1 end end
eq(count, 2, "two cards then show one name")
try("  alpha  ")
"#,
            // 8: spaces at its ends
            r#"
eq(question_title(), "Overwrite this save?", "spaces at the ends are taken off: it asks")
mark_screen()
"#,
            // 9: cancel
            r#"
eq(calls(), "over a.cksave|saves")
try("Alpha")
"#,
            // 10: a capital differs
            r#"
eq(calls(), "save Alpha|saves", "one that differs by a capital is a new save")
eq(question_title(), nil)
try("hidden")
"#,
            // 11: hidden by the filter but compared
            r#"
eq(question_title(), "Overwrite this save?", "a save the filter hides is compared too")
local s = the_screen()
for _, e in ipairs(s.entries) do if e.name == "hidden" then eq(e.this_build, "no") end end
mark_screen()
"#,
            r#"
eq(calls(), "", "cancel sends nothing")
eq(question_title(), nil)
"#,
        ],
    );
    rig.opened(); // 1
    press(&mut rig, "new_save");
    rig.opened(); // 2
    press(&mut rig, "new_save");
    rig.opened(); // 3
    press(&mut rig, "q_overwrite");
    rig.opened(); // 4
    press(&mut rig, "new_save");
    rig.opened(); // 5
    press(&mut rig, "q_overwrite");
    rig.opened(); // 6
    press(&mut rig, "new_save");
    rig.opened(); // 7
    press(&mut rig, "new_save");
    rig.opened(); // 8
    press(&mut rig, "q_overwrite");
    rig.opened(); // 9
    press(&mut rig, "new_save");
    rig.opened(); // 10
    press(&mut rig, "new_save");
    rig.opened(); // 11
    press(&mut rig, "q_cancel");
    rig.opened(); // 12
}
