//! Hit-tag preservation, pointer gating, tag refusals, and find-close precedence tests.

use super::*;

#[test]
fn a_tagged_right_press_whose_row_and_widget_have_gone_still_goes_to_the_thing_its_tag_names() {
    let mut rig = go_rig(
        &[
            "use_many_ledger_places() ctime(1, 1, 0) announce_bars()",
            "announce_ledger()",
            // The ledger list's third row key, before the list is scrolled.
            "stale_key = list_object.row_keys[3] note('stale_key ' .. stale_key)",
            // After the scroll has been dispatched and its retired rows flushed, the widget of that key is gone.
            "note('widget_gone ' .. tostring(require('lib.pointer').widget(stale_key) == nil) .. ' scrolled ' .. list_object:scroll_position())",
            // A right press routed against the earlier drawing reaches the UI now: its tag is the whole target.
            "require('lib.pointer').dispatch({events = {{kind = 'button_down', button = 'right', key = stale_key, inside = false, x = 0, y = 0,
               tag = 'go:location:rowan:1:0'}}, overflow = false, over = false})
             require('lib.pointer').dispatch({events = {{kind = 'button_down', button = 'right', key = stale_key, inside = false, x = 0, y = 0,
               tag = 'go:location:rowan:1:1'}}, overflow = false, over = false})
             require('lib.pointer').dispatch({events = {{kind = 'button_down', button = 'right', key = stale_key, inside = false, x = 0, y = 0,
               tag = 'go:location:rowan:1:0'}}, overflow = true, over = false})
             require('lib.pointer').dispatch({events = {{kind = 'button_down', button = 'middle', key = stale_key, inside = false, x = 0, y = 0,
               tag = 'go:location:rowan:1:0'}}, overflow = false, over = false})
             require('lib.pointer').dispatch({events = {{kind = 'button_down', button = 'right', key = stale_key, inside = false, x = 0, y = 0,
               tag = 'not a go-to tag'}}, overflow = false, over = false})
             announce_go()",
        ],
        1800,
        900,
    );
    rig.opened();
    press_bar(&mut rig, "location");
    rig.opened();
    rig.opened();
    let (x, y) = ledger_origin(&rig);
    // Scroll the 48-row ledger well down, so that its third row leaves the view and its widget is retired.
    rig.feed(&[
        scroll_lines_at(x + 20.0, y + 45.0, -12),
        scroll_lines_at(x + 20.0, y + 45.0, -12),
    ]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    // A later pointer packet ends the dispatch that retired the scrolled-out rows' widgets.
    rig.feed(&[PointerEvent::Move(points(x + 30.0, y + 60.0))]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig.opened();
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line.starts_with("widget_gone true")),
        "the row's widget has gone: {:?}",
        notes(&rig)
            .iter()
            .filter(|line| line.starts_with("widget_gone") || line.starts_with("stale_key"))
            .collect::<Vec<_>>()
    );
    rig.opened();
    assert_eq!(
        go_calls(&rig),
        "location:rowan:false:1",
        "only the right press of this world, in an eligible packet, with a go-to tag, does anything"
    );
}

fn scroll_lines_at(x: f64, y: f64, amount: i32) -> PointerEvent {
    PointerEvent::Scroll {
        position: points(x, y),
        amount: amount * 256,
        unit: ck_window::ScrollUnit::Lines,
    }
}

#[test]
fn a_tag_is_built_only_from_a_thing_that_can_be_named_in_it() {
    // The tag alphabet is 1 to 128 printable ASCII characters (`render.set_hit_tag`); the builder never offers anything else.
    let mut rig = go_rig(
        &[
            "local t = require('lib.go_to')
             local long = string.rep('a', 120)
             note('tags ' .. table.concat({
               tostring(t.tag('location', 'clonmacnoise', 1795, 12)),
               tostring(t.tag('pop', {place = 'clonmacnoise', slot = 1}, 1795, 12)),
               tostring(t.tag('character', 4096, 9007199254740, 3)),
               tostring(t.tag('river', 'erne', 7, 0)),
               tostring(t.tag('location', 'has space', 1, 0)),
               tostring(t.tag('location', 'colon:id', 1, 0)),
               tostring(t.tag('location', 'caf\u{e9}', 1, 0)),
               tostring(t.tag('location', long, 1, 0)),
               tostring(t.tag('pop', {place = 'a', slot = -1}, 1, 0)),
               tostring(t.tag('location', 'rowan', 0, 0)),
               tostring(t.tag('merchant', 'x', 1, 0)),
             }, '|'))
             local kind, id, revision, world = t.parse('go:pop:clonmacnoise#1:1795:12')
             note('parsed ' .. kind .. ' ' .. id.place .. ' ' .. id.slot .. ' ' .. revision .. ' ' .. world)
             note('unparsed ' .. tostring(t.parse('go:location:rowan:1')) .. ' ' .. tostring(t.parse('go:pop:nohash:1:0')))",
        ],
        1800,
        900,
    );
    rig.opened();
    assert!(
        notes(&rig).iter().any(|line| line
            == "tags go:location:clonmacnoise:1795:12|go:pop:clonmacnoise#1:1795:12|go:character:4096:9007199254740:3|go:river:erne:7:0|nil|nil|nil|nil|nil|nil|nil"),
        "{:?}",
        notes(&rig).iter().filter(|line| line.starts_with("tags")).collect::<Vec<_>>()
    );
    assert!(
        notes(&rig)
            .iter()
            .any(|line| line == "parsed pop clonmacnoise 1 1795 12")
    );
    assert!(notes(&rig).iter().any(|line| line == "unparsed nil nil"));
}

/// The tag the published regions give the point `(x, y)`.
fn tag_at(rig: &Rig, x: f64, y: f64) -> Option<String> {
    rig.harness
        .bridge
        .hit_regions()
        .expect("published regions")
        .tag_at(points(x, y))
        .map(str::to_owned)
}

#[test]
fn a_tagged_right_press_is_stopped_by_the_pointer_gate_like_any_keyed_event() {
    let mut rig = go_rig(
        &[
            // A closed gate (the Save/Load screen sets one while a load is pending) swallows keyed events before any widget hears them.
            "local pointer = require('lib.pointer')
             local event = function(tag) return {events = {{kind = 'button_down', button = 'right', key = 'some_key', inside = false,
               x = 0, y = 0, tag = tag}}, overflow = false, over = false} end
             pointer.set_gate(function() return true end)
             pointer.dispatch(event('go:location:rowan:1:0'))
             note('gated ' .. #go_to_calls)
             pointer.set_gate(nil)
             pointer.dispatch(event('go:location:rowan:1:0'))
             note('open ' .. #go_to_calls)",
        ],
        1800,
        900,
    );
    rig.opened();
    assert!(
        notes(&rig).iter().any(|line| line == "gated 0"),
        "the gate stops it"
    );
    assert!(
        notes(&rig).iter().any(|line| line == "open 1"),
        "without the gate it goes"
    );
}

#[test]
fn a_tag_the_scene_refuses_takes_the_rows_earlier_tag_with_it() {
    let mut rig = go_rig(
        &[
            "local windows = require('lib.window')
             local lists = require('lib.list')
             tag_window = windows.new{title = 'tags', content_width = 200, content_height = 60, x = 300, y = 300}
             local function item(tag) return {cells = {{text = 'a', x = 1, align = 'left'}}, tag = tag} end
             make_item = item
             tag_list = lists.new{window = tag_window, x = 0, y = 0, width = 200, rows = 3, tags = true, on_select = function() end,
               items = {item('go:location:rowan:1:0')}}
             local ox, oy = tag_window:content_origin()
             note(string.format('tag_point %g %g', ox + 20, oy + 10))",
            // The same row, now given a tag the scene refuses (a space), then a valid one again.
            "tag_list:set_items({make_item('go:location:has space:1:0')})",
            "tag_list:set_items({make_item('go:location:rowan:2:0')})",
        ],
        1800,
        900,
    );
    rig.opened();
    let point: Vec<f64> = note_after(&rig, "tag_point ")
        .split_whitespace()
        .map(|part| part.parse().unwrap())
        .collect();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        tag_at(&rig, point[0], point[1]).as_deref(),
        Some("go:location:rowan:1:0")
    );
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        tag_at(&rig, point[0], point[1]),
        None,
        "the refused tag took the row's earlier tag with it"
    );
    rig.opened();
    rig.deliver_fixture_frame_at(1800, 900, 2);
    assert_eq!(
        tag_at(&rig, point[0], point[1]).as_deref(),
        Some("go:location:rowan:2:0"),
        "a valid tag works again"
    );
}

#[test]
fn find_closes_first_over_an_open_picker_with_default_and_rebound_close() {
    use ck_input::{Bindings, Key};
    for (binding, key) in [("Escape", Key::Escape), ("F10", Key::F10)] {
        let prelude = r"
game.find_entries = function() return {} end
game.set_find_keyboard_block = host_game.set_find_keyboard_block
";
        let steps = [
            r"
local windows = require('lib.window')
local listbar = require('lib.listbar')
under = windows.new{title='under', content_width=240, content_height=150}
bar = listbar.new{window=under, sorts={{key='name',label='name',first='ascending'}},
 groups={{key='kind',label='kind'}}, on_change=function() end}
bar:view({{name='a',sort={name='a'},filter={kind='one'}}, {name='b',sort={name='b'},filter={kind='two'}}})
bar.filter_button.on_click()
assert(bar.picker ~= nil)
find = require('lib.find_popup')
find.open({width=1800,height=900}, 1, 0)
assert(find.current() and bar.picker ~= nil)
",
            "assert(find.current()==nil and bar.picker~=nil and not under.closed)",
        ];
        let mut rig = rig_with_prelude_at(prelude, &steps, 1800, 900, 2);
        rig.mapper.replace_bindings(
            Bindings::from_entries([("close".into(), vec![binding.into()])]).unwrap(),
        );
        rig.opened();
        if key != Key::Escape {
            rig.mapper.key(Key::Escape, true, false);
            assert_eq!(rig.mapper.take_close_presses(), 0);
            rig.mapper.key(Key::Escape, false, false);
        }
        rig.mapper.key(key, true, false);
        assert_eq!(
            rig.mapper.take_close_presses(),
            1,
            "the configured key generates a close request"
        );
        assert!(
            rig.escape(),
            "the production handler declines after closing find"
        );
        rig.opened();
    }
}
