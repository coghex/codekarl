//! Ledger row right-clicks, title-bar go-to button layout, and go-and-open revision tests.

use super::*;

#[test]
fn a_right_click_on_a_places_row_goes_to_it_without_zoom_and_opens_nothing_where_a_left_click_still_opens()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "announce_go() announce_open('Rowan')",
            "announce_go() announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let point = ledger_row_point(&rig, row);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "location:rowan:false:1");
    assert!(
        !open_state(&rig, "Rowan"),
        "a right-click opens nothing and selects nothing"
    );
    // The left click opens the place as before and asks for no go-to.
    click_ledger_row(&mut rig, row, 1800, 900);
    rig.opened();
    assert_eq!(go_calls(&rig), "location:rowan:false:1");
    assert!(open_state(&rig, "Rowan"), "a left click opens the window");
}

#[test]
fn a_right_click_on_a_pops_row_goes_to_its_place_and_slot_and_on_a_header_or_empty_space_does_nothing()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "announce_go()",
            "announce_go()",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    // Cluain Mhic Nóis (`fada`) holds two pops: the second, a monk's, is slot 1.
    let monk = row_number(&rig, "clergy mide@");
    let point = ledger_row_point(&rig, monk);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "pop:fada#1:false:1");
    let mystery = row_number(&rig, "mystery ");
    let point = ledger_row_point(&rig, mystery);
    right_click(&mut rig, point);
    rig.opened();
    assert!(
        go_calls(&rig).ends_with(";pop:fada#0:false:1"),
        "{}",
        go_calls(&rig)
    );
    let calls = go_calls(&rig);
    // Well below the rows: the list's empty space.
    let (x, y) = ledger_origin(&rig);
    right_click(&mut rig, (x + 20.0, y + 700.0));
    rig.opened();
    assert_eq!(go_calls(&rig), calls, "empty space does nothing");
}

#[test]
fn a_right_click_on_the_places_header_or_the_scroll_bar_does_nothing() {
    let mut rig = go_rig(
        &[
            "use_many_ledger_places() ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "announce_go()",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    // The header is the first row; it stands for no place.
    let point = ledger_row_point(&rig, 1);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "");
    // The 48 places overflow the list, so its scroll bar lies at the right edge of the content.
    let (x, y) = ledger_origin(&rig);
    let content_width = ledger::ledger_content_width(&rig);
    let bar = (x + content_width - 3.0, y + 3.0 * 13.0 * 2.0);
    assert!(
        rig.key_at(bar.0, bar.1)
            .is_none_or(|key| !key.contains("_row_")),
        "the point is on the scroll bar, not on a row"
    );
    right_click(&mut rig, bar);
    rig.opened();
    assert_eq!(go_calls(&rig), "", "the scroll bar is no row");
}

#[test]
fn a_right_click_on_a_character_card_goes_to_that_character_without_zoom_and_opens_no_screen() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_cards() announce_ledger() announce_ledger_tabs()",
            "announce_go() announce_screen()",
            "announce_go() announce_screen()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "characters");
    rig.opened();
    // Cards come in importance order: the first is Niall (1), the third the abbot (3).
    let point = card_point(&rig, 3);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "character:3:false:1");
    assert!(
        notes(&rig).iter().any(|line| line == "screen closed"),
        "a right-click opens no character screen"
    );
}

#[test]
fn a_row_of_a_replaced_world_does_nothing_and_a_refresh_draws_rows_for_the_new_revision() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            // A load: world 1 closes the open ledger, so a right-click where its row was does nothing.
            "ctime(2, 1, 1)",
            "announce_go() announce_bars()",
            "ctime(3, 2, 1)",
            "announce_ledger()",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    rig.opened();
    let point = ledger_row_point(&rig, row);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "", "a row of a replaced world does nothing");
    // Opened again in the loaded world, the ledger draws rows for that world and its revision.
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let point = ledger_row_point(&rig, row);
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(go_calls(&rig), "location:rowan:false:2");
}

#[test]
fn the_title_bar_has_a_go_to_button_with_a_tooltip_whose_click_goes_with_zoom_and_leaves_the_window_open()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) select_place('rowan', 'Rowan')",
            "announce_title('Rowan')",
            "announce_go() announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    rig.opened();
    let title = notes(&rig)
        .into_iter()
        .rev()
        .find_map(|line| line.strip_prefix("title ").map(str::to_owned))
        .expect("the title bar note");
    assert!(title.contains("tip=go to"), "{title}");
    let numbers: Vec<f64> = title
        .split_whitespace()
        .take(4)
        .map(|part| part.parse().unwrap())
        .collect();
    left_click(
        &mut rig,
        (numbers[0] + numbers[2] / 2.0, numbers[1] + numbers[3] / 2.0),
    );
    rig.opened();
    assert_eq!(go_calls(&rig), "location:rowan:true:1");
    assert!(open_state(&rig, "Rowan"), "the window stays open");
}

/// A left click at the point (the title button takes a left click).
fn left_click(rig: &mut Rig, (x, y): (f64, f64)) {
    rig.feed(&[
        PointerEvent::Down(points(x, y)),
        PointerEvent::Up(points(x, y)),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
}

fn title_numbers(rig: &Rig) -> (f64, f64, f64, f64, f64, f64, f64) {
    let title = notes(rig)
        .into_iter()
        .rev()
        .find_map(|line| line.strip_prefix("title ").map(str::to_owned))
        .expect("the title bar note");
    let field = |name: &str| -> (f64, f64) {
        let text = title
            .split_whitespace()
            .find_map(|part| part.strip_prefix(name))
            .unwrap_or_else(|| panic!("no {name} in {title}"));
        let (low, high) = text.split_once("..").expect("a range");
        (low.parse().unwrap(), high.parse().unwrap())
    };
    let tabs = field("tabs=");
    let go = field("go=");
    let close = field("close=");
    let width: f64 = title
        .split_whitespace()
        .find_map(|part| part.strip_prefix("width="))
        .unwrap()
        .parse()
        .unwrap();
    (tabs.0, tabs.1, go.0, go.1, close.0, close.1, width)
}

#[test]
fn on_the_narrowest_panel_with_a_long_name_the_tabs_the_go_to_button_and_the_close_button_stay_apart_and_usable()
 {
    let long = "\u{D3}".repeat(40);
    // A window 300 points wide: a third is narrower than the panel's floor, so the panel is at its narrowest.
    let mut rig = go_rig(
        &[
            &format!("ctime(1, 1, 0) select_place('long', '{long}')"),
            &format!("announce_title('{long}')"),
            &format!("announce_go() announce_open('{long}')"),
        ],
        300,
        600,
    );
    rig.opened();
    rig.opened();
    let (tabs_start, tabs_end, go_start, go_end, close_start, close_end, width) =
        title_numbers(&rig);
    assert!(
        tabs_start >= 0.0 && tabs_end <= go_start,
        "tabs {tabs_start}..{tabs_end} against the button at {go_start}"
    );
    assert!(
        go_end <= close_start,
        "the button ends at {go_end}, the close button starts at {close_start}"
    );
    assert!(
        close_end <= width,
        "the close button ends at {close_end} in a window {width} wide"
    );
    // Every control has width, and the name has clipped to make the room (the first tab shows its tiny label).
    assert!(tabs_end > tabs_start && go_end > go_start && close_end > close_start);
    let title = notes(&rig)
        .into_iter()
        .rev()
        .find(|line| line.starts_with("title "))
        .unwrap();
    assert!(
        title.ends_with("tab_text=\u{D3}"),
        "the name clips first: {title}"
    );
    // The button still works there.
    let numbers: Vec<f64> = title
        .split_whitespace()
        .skip(1)
        .take(4)
        .map(|part| part.parse().unwrap())
        .collect();
    left_click(
        &mut rig,
        (numbers[0] + numbers[2] / 2.0, numbers[1] + numbers[3] / 2.0),
    );
    rig.deliver_fixture_frame_at(300, 600, 2);
    rig.opened();
    assert_eq!(go_calls(&rig), "location:long:true:1");
}

#[test]
fn the_open_function_goes_with_zoom_then_opens_the_location_the_pops_tab_or_the_character_screen_and_for_a_river_only_goes()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "require('lib.go_to').to('location', 'rowan', 1) announce_go() announce_open('Rowan')",
            // The location panel is one window: opening the pop shows its place in it, on the pops tab.
            "require('lib.go_to').to('pop', {place = 'fada', slot = 1}, 1) announce_go()
             note('shows ' .. tabs_by_title['Rowan'].items[1].labels[1] .. ' on ' .. tabs_by_title['Rowan']:current())",
            "require('lib.go_to').to('character', 1, 1) announce_go() announce_screen()",
            "local before = 0 for _ in pairs(window_objects) do before = before + 1 end
             windows_before = before
             require('lib.go_to').to('river', 'erne', 1) announce_go()
             local after = 0 for _ in pairs(window_objects) do after = after + 1 end
             note('windows ' .. before .. ' ' .. after)",
        ],
        1800,
        900,
    );
    rig.opened();
    rig.opened();
    assert_eq!(go_calls(&rig), "location:rowan:true:1");
    assert!(open_state(&rig, "Rowan"));
    rig.opened();
    assert!(
        go_calls(&rig).ends_with(";pop:fada#1:true:1"),
        "{}",
        go_calls(&rig)
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "shows Cluain Mhic N\u{f3}is on pops"),
        "the pops tab of that place shows: {:?}",
        notes(&rig)
            .iter()
            .filter(|line| line.starts_with("shows"))
            .collect::<Vec<_>>()
    );
    rig.opened();
    assert!(
        go_calls(&rig).ends_with(";character:1:true:1"),
        "{}",
        go_calls(&rig)
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line.starts_with("screen id=1 ")),
        "the character screen is open for the character: {:?}",
        notes(&rig)
            .iter()
            .filter(|line| line.starts_with("screen"))
            .collect::<Vec<_>>()
    );
    rig.opened();
    assert!(
        go_calls(&rig).ends_with(";river:erne:true:1"),
        "{}",
        go_calls(&rig)
    );
    assert!(
        notes(&rig).iter().any(|line| {
            line.strip_prefix("windows ").is_some_and(|counts| {
                counts
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .windows(2)
                    .all(|pair| pair[0] == pair[1])
            })
        }),
        "a river opens no window"
    );
}

#[test]
fn a_refused_go_to_opens_nothing_and_the_opener_reads_the_revision_it_was_given() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            // The UI now holds revision 2; the thing is named in revision 1 (a held, older one).
            "ctime(2, 2, 0)
             go_to_refusal = 'revision 1 is retired'
             local ok, reason = require('lib.go_to').to('location', 'fada', 1)
             note('result ' .. tostring(ok) .. ' ' .. tostring(reason))
             announce_open('Cluain Mhic N\u{f3}is')",
            "go_to_refusal = nil
             require('lib.go_to').to('character', 1, 1)
             note('calls ' .. table.concat(character_calls, ','))",
        ],
        1800,
        900,
    );
    rig.opened();
    rig.opened();
    assert!(
        notes(&rig).iter().any(
            |line| line == "result false game.go_to: revision 1 is retired"
                || line.starts_with("result false") && line.ends_with("revision 1 is retired")
        ),
        "{:?}",
        notes(&rig)
            .iter()
            .filter(|line| line.starts_with("result"))
            .collect::<Vec<_>>()
    );
    assert!(
        !open_state(&rig, "Cluain Mhic N\u{f3}is"),
        "a refusal opens no window"
    );
    rig.opened();
    assert!(
        notes(&rig).iter().any(|line| line == "calls 1@1"),
        "the character is read in the revision it was named in, not the newest: {:?}",
        notes(&rig)
            .iter()
            .filter(|line| line.starts_with("calls"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_location_and_pop_openers_read_the_revision_the_camera_went_under_not_the_panels() {
    let mut rig = go_rig(
        &[
            // The UI holds revision 2; the go-to is made under revision 1 (the stub accepts it).
            "ctime(1, 1, 0) ctime(2, 2, 0) announce_bars()",
            "reads_before = #place_calls
             require('lib.go_to').to('location', 'rowan', 1)
             note('reads_location ' .. table.concat(place_calls, ',', reads_before + 1))",
            "reads_before = #place_calls
             require('lib.go_to').to('pop', {place = 'fada', slot = 1}, 1)
             note('reads_pop ' .. table.concat(place_calls, ',', reads_before + 1))",
            // The next revision `game_time` carries refreshes the panel as it always does.
            "reads_before = #place_calls
             ctime(3, 2, 0)
             note('reads_after ' .. table.concat(place_calls, ',', reads_before + 1))",
        ],
        1800,
        900,
    );
    rig.opened();
    rig.opened();
    let location = note_after(&rig, "reads_location ");
    assert!(
        location.contains("rowan@1") && !location.contains("@2"),
        "the location window reads revision 1: {location}"
    );
    rig.opened();
    let pop = note_after(&rig, "reads_pop ");
    assert!(
        pop.contains("fada@1") && !pop.contains("@2"),
        "the pops tab reads revision 1: {pop}"
    );
    rig.opened();
    let after = note_after(&rig, "reads_after ");
    assert!(
        after.contains("@2") && !after.contains("@1"),
        "a later delivery refreshes the panel for the newer revision: {after}"
    );
}
