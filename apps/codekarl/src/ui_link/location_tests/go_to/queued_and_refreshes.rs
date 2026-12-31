//! Queued pointer actions across refreshes, loads, and held presses.

use super::*;

/// The two ways a right-click routed against one frame can reach a ledger that has since been refreshed.
fn queued_right_click(world_after: u32) -> Vec<String> {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            // The refresh: another revision (and maybe another world) with the places in another order, so that row 3 holds another pop.
            &format!(
                "place_data = {{place_data[2], place_data[3], place_data[4], place_data[1]}} ctime(2, 2, {world_after})"
            ),
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    // Row 3 of the pops tab is the monk of Cluain Mhic Nóis (`fada`, slot 1) in revision 1.
    let monk = row_number(&rig, "clergy mide@");
    assert_eq!(monk, 3);
    let point = ledger_row_point(&rig, monk);
    right_click_unseen(&mut rig, point);
    // The refresh happens before the UI is given the packet that carries the click.
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    vec![go_calls(&rig)]
}

#[test]
fn a_right_click_routed_before_a_refresh_goes_to_the_row_it_was_routed_for_in_the_revision_it_was_drawn()
 {
    assert_eq!(queued_right_click(0), ["pop:fada#1:false:1"]);
}

#[test]
fn a_right_click_routed_before_a_load_and_delivered_after_it_does_nothing() {
    assert_eq!(queued_right_click(1), [""]);
}

#[test]
fn a_left_click_whose_press_and_release_straddle_a_refresh_of_the_same_row_still_opens_the_place() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            // A same-world refresh: another revision, the same places in the same order.
            "ctime(2, 2, 0)",
            "announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let (x, y) = ledger_row_point(&rig, row);
    rig.feed(&[PointerEvent::Down(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.feed(&[PointerEvent::Up(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert!(open_state(&rig, "Rowan"), "the click opened the place");
}

/// A pop right-clicked at revision 1 whose row is unchanged by the refresh (the same pop at the same place in the list): the click routed
/// before the refresh keeps the revision it was drawn in, and a click made after it reads the new one.
#[test]
fn a_queued_right_click_on_an_unchanged_row_keeps_its_draw_revision_and_a_fresh_one_reads_the_new_one()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "ctime(2, 2, 0)",
            "announce_go()",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    let monk = row_number(&rig, "clergy mide@");
    let point = ledger_row_point(&rig, monk);
    right_click_unseen(&mut rig, point);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert_eq!(go_calls(&rig), "pop:fada#1:false:1", "the queued click");
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(
        go_calls(&rig),
        "pop:fada#1:false:1;pop:fada#1:false:2",
        "a click made after the refresh"
    );
}

fn queued_left_press(tick_before_delivery: bool) {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "ctime(2, 2, 0)",
            "announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let (x, y) = ledger_row_point(&rig, row);
    // The input link routes the press against the rows of revision 1; the refresh happens before the UI is given it.
    rig.feed(&[PointerEvent::Down(points(x, y))]);
    rig.opened();
    // An input tick comes before the UI is given the press: the link still owns the press's key, which must still be in the scene.
    if tick_before_delivery {
        rig.feed(&[]);
    }
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.feed(&[PointerEvent::Up(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert!(open_state(&rig, "Rowan"), "the click opened the place");
}

#[test]
fn a_left_press_routed_before_a_refresh_and_given_to_the_ui_after_it_still_ends_in_a_click() {
    queued_left_press(false);
}

#[test]
fn the_same_press_still_ends_in_a_click_when_an_input_tick_comes_between_the_refresh_and_its_delivery()
 {
    queued_left_press(true);
}

#[test]
fn a_fresh_right_click_over_a_row_that_a_refresh_removed_does_nothing_even_while_a_left_press_is_held()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            // The refresh leaves the Pops ledger empty.
            "place_data = {} ctime(2, 2, 0)",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    let monk = row_number(&rig, "clergy mide@");
    let point = ledger_row_point(&rig, monk);
    // The left press on the monk has been given to the UI when the list is refreshed away under it.
    rig.feed(&[PointerEvent::Down(points(point.0, point.1))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    // Still holding the left button, a fresh right-click lands where the row was.
    right_click(&mut rig, point);
    rig.opened();
    assert_eq!(
        go_calls(&rig),
        "",
        "the row has gone: nothing is there to go to"
    );
}

/// How many regions of the list whose row `key` is are published (the click that opens the place adds the place window's own lists, which
/// are not counted).
fn row_hit_count(rig: &Rig, key: &str) -> usize {
    let prefix = format!("{}_row_", key.split("_row_").next().expect("a row key"));
    rig.harness
        .bridge
        .hit_regions()
        .expect("published regions")
        .regions()
        .iter()
        .filter(|region| region.key().starts_with(&prefix))
        .count()
}

#[test]
fn a_press_and_its_release_both_routed_before_a_refresh_is_delivered_still_end_in_a_click() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "ctime(2, 2, 0)",
            "announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let (x, y) = ledger_row_point(&rig, row);
    rig.feed(&[PointerEvent::Down(points(x, y))]);
    // The refresh, then the release routed against the refreshed rows, and only then is the UI given both events.
    rig.opened();
    rig.feed(&[PointerEvent::Up(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert!(open_state(&rig, "Rowan"), "the click opened the place");
}

#[test]
fn a_fresh_right_click_on_a_row_an_empty_refresh_removed_does_nothing_at_any_point_of_it() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "place_data = {} ctime(2, 2, 0)",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    let monk = row_number(&rig, "clergy mide@");
    let (x, y) = ledger_row_point(&rig, monk);
    rig.opened();
    // Before the UI has been given anything: the corners and the middle of the row that was.
    for point in [(x, y), (x + 150.0, y - 12.0), (x + 300.0, y + 12.0)] {
        right_click_unseen(&mut rig, point);
    }
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert_eq!(go_calls(&rig), "");
}

#[test]
fn a_right_click_routed_while_a_left_press_is_held_and_given_to_the_ui_after_a_refresh_still_goes_to_its_row()
 {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "ctime(2, 2, 0)",
            "announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    let monk = row_number(&rig, "clergy mide@");
    let point = ledger_row_point(&rig, monk);
    rig.feed(&[PointerEvent::Down(points(point.0, point.1))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    // The right-click is routed while the left button is held and the pop is still drawn; the refresh comes before the UI is given it.
    right_click_unseen(&mut rig, point);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.feed(&[PointerEvent::Up(points(point.0, point.1))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert_eq!(go_calls(&rig), "pop:fada#1:false:1");
}

#[test]
fn two_refreshes_during_one_hold_leave_no_hit_region_behind_after_the_release() {
    let mut rig = go_rig(
        &[
            "ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            "ctime(2, 2, 0)",
            "ctime(3, 3, 0)",
            "announce_open('Rowan')",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    let row = row_number(&rig, "Rowan@1:left");
    let (x, y) = ledger_row_point(&rig, row);
    let key = rig.key_at(x, y).expect("a row is hit");
    let before = row_hit_count(&rig, &key);
    rig.feed(&[PointerEvent::Down(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.feed(&[PointerEvent::Up(points(x, y))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        row_hit_count(&rig, &key),
        before,
        "the same regions as before the hold"
    );
    assert!(open_state(&rig, "Rowan"), "the click opened the place");
}

/// A right-click on the monk of `fada` routed against revision 1, then `count` refreshes before the UI is given it: what it goes to.
fn queued_across_refreshes(count: u32) -> String {
    let mut refresh_steps = String::new();
    for revision in 2..2 + count {
        write!(refresh_steps, "ctime({revision}, {revision}, 0) ").expect("a string takes text");
    }
    let steps = [
        "ctime(1, 1, 0) announce_bars()".to_owned(),
        "announce_ledger()".to_owned(),
        refresh_steps,
        "announce_go()".to_owned(),
    ];
    let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
    let mut rig = go_rig(&steps, 1800, 900);
    rig.opened();
    press_bar(&mut rig, "pops");
    rig.opened();
    let monk = row_number(&rig, "clergy mide@");
    let point = ledger_row_point(&rig, monk);
    right_click_unseen(&mut rig, point);
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    go_calls(&rig)
}

#[test]
fn a_queued_right_click_keeps_its_target_across_any_number_of_refreshes() {
    // The event carries what its row stood for: nothing expires with the number of refreshes between routing and dispatch.
    assert_eq!(queued_across_refreshes(2), "pop:fada#1:false:1");
    assert_eq!(queued_across_refreshes(9), "pop:fada#1:false:1");
    assert_eq!(queued_across_refreshes(40), "pop:fada#1:false:1");
}
