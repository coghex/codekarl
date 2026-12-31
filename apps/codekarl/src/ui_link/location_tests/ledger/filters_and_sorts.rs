//! Shipped ledger list-bar pickers, filtering, sorting, and revision persistence tests.

use super::*;

#[test]
fn the_places_list_is_shorter_by_the_bar_and_its_pickers_offer_the_kinds_and_the_three_sorts() {
    let mut rig = shipped_ledger_rig(
        "location",
        &[
            "announce_ledger() announce_bar()",
            "announce_picker()",
            "announce_picker()",
        ],
    );
    rig.opened();
    let geometry = note_with(&rig, "ledger_list ");
    let numbers: Vec<u32> = geometry
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().unwrap())
        .collect();
    let (list_rows, view, content) = (numbers[0], numbers[1], numbers[2]);
    // The content is 892 - title - padding tall; the bar takes 19 UI pixels (38 points) at its bottom, and the list is whole rows.
    assert_eq!(view, list_rows * 26, "{geometry}");
    assert_eq!(list_rows, (content - 38) / 26, "{geometry}");
    // Its buttons: 13 by 15 UI pixels, their tops 17 pixels above the content's bottom edge, the sort at the content's right edge.
    let filter = note_with(&rig, "bar_filter_rect ");
    let sort = note_with(&rig, "bar_sort_rect ");
    let width = ledger_content_width(&rig);
    assert_eq!(
        sort,
        format!(
            "bar_sort_rect {} {} 26 30",
            width - 26.0,
            f64::from(content) - 34.0
        )
    );
    assert_eq!(
        filter,
        format!(
            "bar_filter_rect {} {} 26 30",
            width - 58.0,
            f64::from(content) - 34.0
        )
    );
    assert!(
        f64::from(view) <= f64::from(content) - 34.0,
        "the list ends above the buttons"
    );

    click(&mut rig, "bar_filter");
    rig.opened();
    assert_eq!(
        note_with(&rig, "picker "),
        "picker filter cashel,ceremonial ground,crannog,hillfort,monastery,promontory fort,ringfort"
    );
    click(&mut rig, "bar_sort");
    rig.opened();
    assert_eq!(
        note_with(&rig, "picker "),
        "picker sort default,name,people,food"
    );
    assert!(
        rig.control_receiver
            .try_iter()
            .all(|message| !matches!(message, crate::game::core::Message::MarkUnsaved)),
        "list filtering and sorting are navigation"
    );
}

#[test]
fn ticking_ringfort_shows_the_header_and_the_ten_ringforts_in_file_order_and_their_rows_still_click_and_hover_as_places()
 {
    let ringforts = shipped_places_of("ringfort");
    assert_eq!(ringforts.len(), 19, "the shipped scenario's ringforts");
    let mut rig = shipped_ledger_rig(
        "location",
        &[
            "announce_ledger() announce_bar()",
            "announce_picker()",
            // The third shown row's name cell: the hover source gives that place's location tooltip.
            "announce_bar() note('header ' .. list_object.items[1].cells[1].text .. ' items=' .. #list_object.items) list_object.items[4].tooltip(0, 0, 1) note('hover_class ' .. last_content.class .. ' ' .. tostring(last_content.args.place))",
            "announce_last_place_call()",
        ],
    );
    rig.opened();
    assert!(
        note_with(&rig, "shown ").starts_with("shown 125 of 125"),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(
        note_with(&rig, "count "),
        "count ",
        "no count with nothing ticked"
    );
    click(&mut rig, "bar_filter");
    rig.opened();
    click_pick(&mut rig, "ringfort");
    rig.opened();
    let expected_ids: Vec<&str> = ringforts.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        note_with(&rig, "shown_ids "),
        format!("shown_ids {}", expected_ids.join(","))
    );
    assert!(
        note_with(&rig, "shown ").starts_with("shown 19 of 125 scroll=0"),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(note_with(&rig, "count "), "count 19 of 125");
    assert_eq!(note_with(&rig, "header "), "header name items=20");
    assert_eq!(
        note_with(&rig, "hover_class "),
        format!("hover_class location {}", ringforts[2].0)
    );
    // The third shown row is the list's fourth row (the header is first): a click opens that ringfort.
    click_ledger_row(&mut rig, 4, 1800, 900);
    rig.opened();
    assert_eq!(
        note_with(&rig, "last_place_call "),
        format!("last_place_call {}@1", ringforts[2].0)
    );
}

#[test]
fn the_people_sort_puts_the_most_first_and_the_places_without_people_last_in_both_directions() {
    // Every shipped place has people, so two of them get views with no pops (no people cell, no value to sort by). Only two
    // others have a food figure.
    let ringforts = shipped_places_of("ringfort");
    let extra = format!(
        r#"
local real_actual_place = window.actual_place
EMPTY = {{["{}"] = true, ["{}"] = true}}
FOOD = {{["{}"] = 5, ["{}"] = 900}}
window.actual_place = function(id, revision)
  local view = real_actual_place(id, revision)
  if EMPTY[id] then view.pops = {{}} end
  view.sustainability_pm = FOOD[id] or false
  return view
end
function announce_food(name) note(name .. " " .. last_shown[1].place.id .. "," .. last_shown[2].place.id) end
"#,
        ringforts[0].0, ringforts[4].0, ringforts[1].0, ringforts[2].0
    );
    let mut rig = shipped_ledger_rig_with(
        "location",
        &extra,
        &[
            "announce_ledger() announce_bar()",
            "announce_picker()",
            "check_people_order(true) announce_picker()",
            "check_people_order(false) announce_picker()",
            "announce_bar()",
            "bar_object:choose(3) announce_food('food_most') bar_object:choose(3) announce_food('food_least')",
        ],
    );
    rig.opened();
    let initial = note_with(&rig, "shown_ids ");
    click(&mut rig, "bar_sort");
    rig.opened();
    click_pick(&mut rig, "people");
    rig.opened();
    let order = note_with(&rig, "people_order ");
    assert!(
        order.starts_with("people_order with=121 without=4 "),
        "the two places with no people are last: {order}"
    );
    click_pick(&mut rig, "people");
    rig.opened();
    let again = note_with(&rig, "people_order ");
    assert!(
        again.starts_with("people_order with=121 without=4 "),
        "still last, with the fewest first: {again}"
    );
    // "default" restores the file order.
    click_pick(&mut rig, "default");
    rig.opened();
    assert_eq!(note_with(&rig, "shown_ids "), initial);
    // The places without a food figure come after the ones with one, in both directions.
    rig.opened();
    let (low, high) = (&ringforts[1].0, &ringforts[2].0);
    assert_eq!(
        note_with(&rig, "food_most "),
        format!("food_most {high},{low}")
    );
    assert_eq!(
        note_with(&rig, "food_least "),
        format!("food_least {low},{high}")
    );
}

#[test]
fn the_pops_tab_filters_by_type_and_culture_together_sorts_by_place_and_its_rows_still_open_their_places_pops()
 {
    let mut rig = shipped_ledger_rig(
        "pops",
        &[
            "announce_ledger() announce_bar() local first = last_given[1] note('first_pop|' .. first.sort.type .. '|' .. first.sort.culture)",
            "announce_picker()",
            r#"
local want_type, want_culture = last_given[1].sort.type, last_given[1].sort.culture
local count = 0
for _, row in ipairs(last_given) do
  if row.sort.type == want_type and row.sort.culture == want_culture then count = count + 1 end
end
eq_that(#last_shown, count, "only the pops with both")
for _, row in ipairs(last_shown) do
  expect_that(row.sort.type == want_type and row.sort.culture == want_culture, "a pop without both is shown")
end
expect_that(count < #last_given, "the two ticks narrowed the list")
note("both " .. count)
announce_bar()
"#,
            "announce_picker()",
            r#"
for index = 2, #last_shown do
  expect_that(last_shown[index - 1].sort.place <= last_shown[index].sort.place, "place order " .. index)
end
-- The first shown row: its people cell's hover source is that pop's `pop_size`, and a click opens that place's pops tab.
list_object.items[1].tooltip(0, 0, 2)
local row = last_shown[1]
note("pop_hover " .. last_content.class .. " " .. tostring(last_content.args.place) .. " " .. tostring(last_content.args.pop))
note("first_place " .. row.place.id .. " " .. row.place.name)
"#,
            r#"
local row = last_shown[1]
local panel = window_objects[row.place.name]
note("panel_tab " .. tostring(panel ~= nil and tabs_by_title[row.place.name]:current()))
"#,
        ],
    );
    rig.opened();
    let first = note_with(&rig, "first_pop|");
    let mut parts = first.split('|').skip(1);
    let (kind, culture) = (
        parts.next().unwrap().to_owned(),
        parts.next().unwrap().to_owned(),
    );
    click(&mut rig, "bar_filter");
    rig.opened();
    let picker = note_with(&rig, "picker ");
    assert!(
        picker.starts_with("picker filter type,")
            && picker.contains(",religion,")
            && picker.contains(",culture,"),
        "the three groups, each under its heading: {picker}"
    );
    click_pick(&mut rig, &kind.replace('_', " "));
    click_pick(&mut rig, &culture.replace('_', " "));
    rig.opened();
    // Sort by place: the sort picker's fourth row.
    click(&mut rig, "bar_sort");
    rig.opened();
    assert_eq!(
        note_with(&rig, "picker "),
        "picker sort default,type,culture,people,place"
    );
    click_pick(&mut rig, "place");
    rig.opened();
    let hover = note_with(&rig, "pop_hover ");
    assert!(hover.starts_with("pop_hover pop_size "), "{hover}");
    click_ledger_row(&mut rig, 1, 1800, 900);
    rig.opened();
    assert_eq!(note_with(&rig, "panel_tab "), "panel_tab pops");
}

#[test]
fn a_ticked_box_stays_ticked_across_a_new_economy_revision_and_a_new_window_size() {
    let mut rig = shipped_ledger_rig(
        "location",
        &[
            "announce_ledger() announce_bar()",
            "announce_picker()",
            "announce_bar()",
            "time(1, 2) announce_bar() note('last_call ' .. place_calls[#place_calls])",
            "announce_bar()",
        ],
    );
    rig.opened();
    click(&mut rig, "bar_filter");
    rig.opened();
    click_pick(&mut rig, "ringfort");
    rig.opened();
    assert!(note_with(&rig, "shown ").starts_with("shown 19 of 125"));
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=1 sort=nil bars=1"
    );
    rig.opened();
    assert!(
        note_with(&rig, "last_call ").ends_with("@2"),
        "the rows were refreshed for revision 2: {:?}",
        notes(&rig)
    );
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=1 sort=nil bars=1"
    );
    assert!(
        note_with(&rig, "shown ").starts_with("shown 19 of 125"),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(note_with(&rig, "count "), "count 19 of 125");
    // A new window size closes the open picker, and the choices stay (the same bar, rebuilt around).
    rig.deliver_fixture_frame_at(1500, 900, 2);
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=1 sort=nil bars=1"
    );
    assert!(
        note_with(&rig, "shown ").starts_with("shown 19 of 125"),
        "{:?}",
        notes(&rig)
    );
    assert_eq!(note_with(&rig, "count "), "count 19 of 125");
}

#[test]
fn the_sort_and_the_scroll_stay_across_a_revision_a_change_starts_the_list_from_its_first_row_and_a_tab_or_reopening_starts_again()
 {
    let mut rig = shipped_ledger_rig(
        "location",
        &[
            "announce_ledger() announce_bar()",
            "announce_picker()",
            "announce_bar()",
            "announce_bar()",
            "time(1, 2) announce_bar()",
            "announce_picker()",
            "announce_bar()",
            "announce_bar()",
            "announce_ledger_tabs()",
            "announce_bar() announce_ledger_tabs()",
            "announce_bar()",
            "bar_object:choose(2) announce_bar() announce_ledger()",
            "announce_ledger() announce_bar()",
        ],
    );
    rig.opened();
    click(&mut rig, "bar_sort");
    rig.opened();
    click_pick(&mut rig, "people");
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=2 bars=1"
    );
    assert_eq!(shown_scroll(&rig), 0);
    // The list scrolls under the wheel (the picker stays open: a wheel is not a press).
    let (origin_x, origin_y) = ledger_origin(&rig);
    rig.feed(&[scroll_lines(origin_x + 20.0, origin_y + 45.0, -3)]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    let scrolled = shown_scroll(&rig);
    assert!(scrolled > 0, "{:?}", notes(&rig));
    // A new economy revision refreshes the rows; the choice and the scroll stay, and so does the open picker.
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=2 bars=1"
    );
    assert_eq!(
        shown_scroll(&rig),
        scrolled,
        "the scroll stays across a revision"
    );
    // A change (the chosen row pressed again) starts the list from its first row.
    rig.opened();
    click_pick(&mut rig, "people");
    rig.opened();
    assert_eq!(
        shown_scroll(&rig),
        0,
        "after a change the list shows from its first row"
    );
    // A new window size keeps the choice.
    rig.deliver_fixture_frame_at(1500, 900, 2);
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=2 bars=1"
    );
    // The tab changes: a new bar, nothing chosen; then back, a new bar again.
    rig.opened();
    click_tab(&mut rig, "pops");
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=nil bars=2"
    );
    click_tab(&mut rig, "locations");
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=nil bars=3"
    );
    // Chosen again, then the ledger is closed and opened: a new bar.
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=2 bars=3"
    );
    assert!(rig.escape(), "Escape closes the ledger window");
    press_bar(&mut rig, "location");
    rig.opened();
    assert_eq!(
        note_with(&rig, "bar_state "),
        "bar_state ticks=0 sort=nil bars=4"
    );
}

/// Lua that checks the ledger's list against the row width: `narrow` is whether the list overflows its view (so it has its scroll bar and
/// its rows are 5 UI pixels narrower), and every column of the places tab is that much to the left.
pub(super) const LEDGER_WIDTH_CHECKS: &str = r"
function check_places_width(narrow, label)
  local px = window_objects.ledger.content_width // 2
  local row_px = narrow and px - 5 or px
  local items = list_object.items
  expect_that((#items * 26 > list_object.view_height) == narrow, label .. ': the list overflows is ' .. tostring(narrow))
  eq_that(items[1].cells[2].x, row_px - 37, label .. ': the people heading')
  eq_that(items[1].cells[3].x, row_px - 3, label .. ': the food heading')
  for index = 2, #items do
    local cells = items[index].cells
    if cells[2] ~= nil and cells[2].text == 'abandoned' then
      eq_that(cells[2].x, row_px - 3, label .. ': abandoned of row ' .. index)
      expect_that(cells[3] == nil, label .. ': abandoned has no figures')
    elseif cells[2] ~= nil then
      eq_that(cells[2].x, row_px - 37, label .. ': people of row ' .. index)
      eq_that(cells[3].x, row_px - 3, label .. ': food of row ' .. index)
    end
    expect_that(font.layout(cells[1].text).width <= row_px - 72, label .. ': a name is cut to the room')
  end
end
function check_pops_width(narrow, label)
  local px = window_objects.ledger.content_width // 2
  local row_px = narrow and px - 5 or px
  local items = list_object.items
  expect_that((#items * 26 > list_object.view_height) == narrow, label .. ': the list overflows is ' .. tostring(narrow))
  for index = 1, #items do
    local cells = items[index].cells
    eq_that(cells[1].x, 16, label .. ': the type and culture')
    eq_that(cells[2].x, row_px - 70, label .. ': the people of row ' .. index)
    eq_that(cells[3].x, row_px - 66, label .. ': the place of row ' .. index)
    expect_that(font.layout(cells[1].text).width <= row_px - 120 - 16 + 16, label .. ': cut to the room')
    expect_that(font.layout(cells[3].text).width <= 63, label .. ': the place is cut as before')
  end
end
";
