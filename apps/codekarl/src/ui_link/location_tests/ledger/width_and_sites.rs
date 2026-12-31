//! Overflow row-width layout, scrolled click routing, abandoned sites, and hover repaint tests.

use super::*;

#[test]
fn with_more_rows_than_fit_the_places_tab_lays_its_header_and_rows_out_against_the_row_width() {
    let mut rig = rig(&[
        "use_many_ledger_places(); time(1, 1) announce_bars()",
        "announce_ledger()",
        r"local function expect_that(ok, message) if not ok then error(message, 2) end end
local function eq_that(actual, wanted, message)
  if actual ~= wanted then error(message .. ': got ' .. tostring(actual) .. ', wanted ' .. tostring(wanted), 2) end
end
local px = window_objects.ledger.content_width // 2
local items = list_object.items
expect_that(#items * 26 > list_object.view_height, 'more rows than fit')
eq_that(items[1].cells[2].x, px - 5 - 37, 'the people heading is 5 pixels further left than at the full width')
eq_that(items[1].cells[3].x, px - 5 - 3, 'the food heading')
local with_people, cut = 0, 0
for index = 2, #items do
  local cells = items[index].cells
  if cells[2] ~= nil then
    with_people = with_people + 1
    eq_that(cells[2].x, px - 5 - 37, 'people')
    eq_that(cells[3].x, px - 5 - 3, 'food')
  end
  local width = font.layout(cells[1].text).width
  expect_that(width <= px - 5 - 72, 'a long name is cut to the narrower room')
  if cells[1].text:find('%.%.$') then
    cut = cut + 1
    expect_that(width > px - 5 - 72 - 8, 'and no shorter than it must be')
  end
end
expect_that(with_people > 0 and cut > 0, 'rows with people and a cut name were seen')
note('width ok')",
    ]);
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "width ok"));
}

#[test]
fn the_pops_tab_lays_its_rows_out_against_the_row_width_when_they_overflow() {
    let mut rig = shipped_ledger_rig_with(
        "pops",
        LEDGER_WIDTH_CHECKS,
        &["check_pops_width(true, 'pops') note('pops width ok')"],
    );
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "pops width ok"));
}

#[test]
fn a_filter_that_leaves_few_rows_gives_the_full_width_again_unticking_the_narrower_and_a_revision_or_resize_keeps_the_rule()
 {
    let mut rig = shipped_ledger_rig_with(
        "location",
        LEDGER_WIDTH_CHECKS,
        &[
            "announce_ledger() announce_bar() check_places_width(true, 'all 94 places')",
            "announce_picker()",
            "check_places_width(false, 'ringforts only: 10 rows and the heading fit') eq_that(bar_object.ticks, 1, 'one box ticked')",
            "check_places_width(true, 'unticked')",
            "time(1, 2)",
            "check_places_width(true, 'a new economy revision')",
            "check_places_width(true, 'a new window size') note('ledger done')",
        ],
    );
    rig.opened();
    // The list bar's strip, its buttons and its choices are where they were.
    let content = ledger_content_height(&rig);
    let width = ledger_content_width(&rig);
    assert_eq!(
        note_with(&rig, "bar_sort_rect "),
        format!("bar_sort_rect {} {} 26 30", width - 26.0, content - 34.0)
    );
    assert_eq!(
        note_with(&rig, "bar_filter_rect "),
        format!("bar_filter_rect {} {} 26 30", width - 58.0, content - 34.0)
    );
    click(&mut rig, "bar_filter");
    rig.opened();
    assert_eq!(
        note_with(&rig, "picker "),
        "picker filter cashel,ceremonial ground,crannog,hillfort,monastery,promontory fort,ringfort"
    );
    click_pick(&mut rig, "ringfort");
    rig.opened();
    click_pick(&mut rig, "ringfort");
    rig.opened();
    rig.opened();
    rig.opened();
    rig.deliver_fixture_frame_at(1500, 900, 2);
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "ledger done"));
}

#[test]
fn a_click_on_a_filtered_sorted_and_scrolled_overflowing_row_opens_that_rows_place() {
    let mut rig = shipped_ledger_rig_with(
        "location",
        LEDGER_WIDTH_CHECKS,
        &[
            "announce_ledger() announce_bar()",
            // Sorted by name, scrolled 3 rows: the second row in view is the fifth of the list, the fourth place shown.
            "bar_object:choose(1) list_object:set_pos(78) check_places_width(true, 'sorted and scrolled') note('expect ' .. last_shown[4].place.id)",
            "note('last_call ' .. place_calls[#place_calls])",
        ],
    );
    rig.opened();
    rig.opened();
    let expected = note_with(&rig, "expect ")["expect ".len()..].to_owned();
    click_ledger_row(&mut rig, 2, 1800, 900);
    rig.opened();
    let opened = note_with(&rig, "last_call ");
    assert!(
        opened.starts_with(&format!("last_call {expected}@")),
        "the click opened {opened}, the row's place is {expected}"
    );
}

#[test]
fn shipped_abandoned_sites_survive_ledger_tooltip_and_panel_paths() {
    let mut rig = shipped_ledger_rig(
        "location",
        &[
            r"local found = 0
        for _, row in ipairs(last_given) do
          if row.place.state == 'abandoned' then
            found = found + 1; row.lay(1000)
            eq_that(row.cells[2].text, 'abandoned', 'abandoned label')
            expect_that(row.cells[1].text:find('ceremonial ground', 1, true) ~= nil, 'kind label')
            expect_that(row.cells[3] == nil, 'no figures')
          end
        end
        eq_that(found, 2, 'both sites in Places')
        local emain
        for _, row in ipairs(last_given) do if row.place.id == 'emain_macha' then emain = row end end
        local tip = emain.tooltip(0, 0, 1)
        eq_that(tip.title, 'Navan Fort', 'tooltip title (the English name, the default choice)')
        eq_that(tip[1][1], 'ceremonial ground', 'tooltip kind')
        eq_that(tip[2][1].term, 'abandoned', 'tooltip term')
        callbacks.select({id='emain_macha', name='Emain Macha', kind='ceremonial_ground', size=1, state='abandoned'})
        note('abandoned panel opened')",
            "select_place('armagh', 'Ard Mhacha'); note('active panel opened')",
        ],
    );
    rig.opened();
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "abandoned panel opened")
    );
    assert!(
        rows(&rig).iter().any(|line| line.contains("abandoned")),
        "{:?}",
        rows(&rig)
    );
    rig.opened();
    assert!(notes(&rig).iter().any(|line| line == "active panel opened"));
    assert!(
        rows(&rig).iter().any(|line| line.starts_with("people@1:")),
        "{:?}",
        rows(&rig)
    );

    let mut pops = shipped_ledger_rig(
        "pops",
        &[
            "for _, row in ipairs(last_given) do expect_that(row.place.state ~= 'abandoned', 'abandoned site in Pops') end; note('pops checked')",
        ],
    );
    pops.opened();
    assert!(notes(&pops).iter().any(|line| line == "pops checked"));
}

#[test]
fn a_hovered_ledger_row_repaints_its_fill_and_text_after_a_colour_setting() {
    let prelude = r"
local set_tint = render.set_tint
recorded_tints = {}
render.set_tint = function(quad, tint) recorded_tints[quad] = tint; set_tint(quad, tint) end
colours_override = {}
settings.colours = function() return colours_override end
settings.set = function(name, value) colours_override[name:match('ui%.colours%.(.+)')] = value end
";
    let mut rig = rig_with_prelude_at(
        prelude,
        &[
            "time(1, 1) announce_bars()",
            "announce_ledger()",
            r"
assert(list_object.hover_row == 2)
settings.set('ui.colours.general', '#ece3cb')
",
            r"
assert(recorded_tints[list_object.hover_quad] == '#ece3cb', 'hover fill')
assert(list_object.lines[2].lines[1].ck_test_runs[1].colour == '#15110a', 'hover text')
",
        ],
        1800,
        900,
        2,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let (x, y) = ledger_origin(&rig);
    rig.feed(&[PointerEvent::Move(points(x + 20.0, y + 39.0))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
}
