# UI subsystems: lists, pickers, pause menu and scroll bar

Extracted verbatim from [docs/ui-design.md](../ui-design.md) (§3.14–§3.16) to keep the UI design index compact.

### 3.14 The list bar and its pickers (accepted, CK-295 and CK-296)

Every list has two small buttons under it at the right, **filter** and **sort**. Each opens a **picker**: a small panel of choices
for that list. The owner asked for them on 2026-11-13 (UI polish item 2): "i want two small buttons at the bottom right side of
lists, the filter button with a filter icon, and the sort button with an arrow down icon. these will act differently based on the
list they are working on."

- **The records** are `owner-direction-lists-designer4-r1.md` to `-r5.md` in `.pipeline/coordination/ui-polish-design/`, and the
  look the owner chose is `mockups/lists-r2.html` there.
- **The name** "picker" is the owner's choice of word: "these should not be called popups, popups will be a real feature we add in
  the future".
- **The slices:** the goods' tags are CK-294 (`docs/economy-design.md` §3.1), the module and the ledger are CK-295, and the
  location panel is CK-296.

Lengths below are in UI pixels.

- **One module,** `scripts/ui/lib/listbar.lua`, is the bar and both pickers. `lib/list.lua` and `lib/cards.lua` did not change.
  - `listbar.new{window, sorts, groups, on_change}` makes a bar for one open window. `sorts` is the sort picker's orders, each
    `{key, label, first}` with `first` either `"ascending"` or `"descending"`. `groups` is the filter's groups, each `{key, label}`.
    Since CK-304 it also takes `ticked`, the boxes ticked at the start (starting ticks, below).
  - **The bar does not know the list widget.** The caller gives it the list's rows, `bar:view(rows)`, and shows the rows that
    come back: a new array of the caller's own row tables, those that pass the filter, in the chosen order. A row carries
    `sort` (a string or a number for each sort key, or none) and `filter` (a string, or an array of strings, for each group key,
    or none).
  - **It uses the bottom 19 pixels** of its window's content area (`listbar.HEIGHT`), and the caller makes its list that much
    shorter. It is an attached item of its window, so it follows the window and goes when the window closes.
  - **The choices are the bar's alone.** A new bar has the default order and, unless its caller gives starting ticks, nothing
    ticked. Nothing of them outlives
    `bar:destroy()`, and nothing is written to a file. The owner: "dont save it, just reset it everytime the list is brought up".
- **The two buttons** are icon buttons in the window's kind, 13 by 15: `filter`, a funnel, and `sort`, an arrow down beside four bars.
  - The sort button's right edge is the content's right edge, the filter button's left edge is 16 pixels left of the sort
    button's, and their tops are 17 pixels above the content's bottom.
  - Their labels (§3.13) are `filter` and `sort`.
  - The filter button is drawn selected while any box is ticked, and the sort button while the order is not the default.
  - Pressing a button opens its picker, and pressing it again closes it.
- **The count:** while any box is ticked, the bar shows `N of M` left of the filter button: the rows showing, of the rows given to
  `view`. Its right end is 5 pixels left of the button and its top 2 pixels below the buttons' top. The numbers are in the theme's
  `number` colour and ` of ` in `dim`. With nothing ticked there is no count.
- **The filter rule** is the owner's: "the list starts unticked and showing everything, press a tick and it resets to a whitelist
  with the single checked box". Its first half, that every list starts unticked, was retired on 2026-11-14 (starting ticks,
  below); the rest stands.
  - With nothing ticked every row shows.
  - Otherwise a row shows when, in **every group that has a ticked box**, one of the row's values is ticked. Two ticks in one
    group show the rows of either; ticks in two groups show the rows that match both.
  - A row with no value in a group shows only while that group has nothing ticked.
- **Starting ticks (CK-304).** The owner retired the rule that every list starts with nothing ticked: "this is an exception to
  that rule, and that rule is not applicable anymore, i expect to add other exceptions like this in the future"
  (`owner-direction-save-load-designer-r2.md`). So a list may choose what its filter starts with, and a list that chooses
  nothing still starts with nothing ticked.
  - `listbar.new` takes `ticked`: a list of boxes, each `{group = <one of the groups' keys>, value = <a string>}`. Anything
    else is an error.
  - **A bar so made is as if the player had ticked those boxes by hand:** its filter button is selected, its count shows once
    it is given rows, "all" clears the ticks, and the filter rule is the ordinary one. A value that no row has is still a box,
    ticked.
  - The bar copies the list, so clearing it changes nothing for the next bar its caller makes from the same list.
  - **Since CK-305 the save list uses it:** it opens with "this version" ticked (§3.23), which is what it was built for.
    The five lists in the table below start with nothing ticked.
- **The order.**
  - **The default** is the order of the rows as given, which is the data's own. The owner: "start the lists with the data file
    order".
  - **A sort** is first in its `first` direction and, chosen again, in the other.
  - Numbers compare as numbers. Texts compare without regard to case, with á é í ó ú counted as a e i o u.
  - Rows with equal values keep the default order, in both directions.
  - Rows with no value for the chosen sort come last, in both directions, in the default order.
- **A picker** is a cut-3 panel (§3.7) in its window's kind, with no title bar.
  - **Where:** its right edge is the content's right edge and there is one clear pixel between its bottom edge and the buttons'
    top. The panel is 8 wider and 6 taller than what it holds, which starts 4 from its left edge and 3 from its top.
  - **Above its window, below tooltips:** it is made when it opens, as its window's last attached item (`window:attach` in
    `lib/window.lua`: attached items are drawn above the content, in attach order).
  - Its rows are 13 high. The row under the pointer is filled with the kind's `row_hover`, except the sort picker's chosen row,
    which keeps its own fill.
  - A press on a row or on "all" leaves the picker open. The wheel over a picker never scrolls the list under it.
  - **Too tall:** a picker's top is never above its window's content top. One with more rows than fit is as tall as that
    leaves, and its rows scroll with the wheel as a list's rows do, clipped. Since CK-299 it then has the scroll bar (§3.16):
    the panel is 5 wider, growing to the left, and the bar stands in that room beside the rows. A press on the bar does not
    close the picker.
- **The filter picker.**
  - **"all"** is a text button at the top left. It is drawn selected while nothing is ticked, and pressing it unticks every box. It
    stays in place when the rows scroll.
  - The rows start 16 pixels below the top of the panel's content, group after group.
  - **Headings:** with more than one group, each group starts with a heading row, its label in `dim`. With one group there is
    no heading.
  - **A box row** is a checkbox and a label 12 pixels in, and a press anywhere on the row ticks or unticks it. The checkbox is a
    7 by 7 outline one pixel thick in the kind's text colour; a ticked one has a filled 3 by 3 square at its centre. The owner
    chose the square over a tick mark: "i want the square".
  - **A group's boxes** are the distinct values of the rows last given to `view`, and any value that is still ticked though no
    row has it now. A box's label is its value with `_` drawn as a space, and the boxes are in label order.
  - The content is 4 wider than the widest of the "all" button, a heading, and a label with its 12 pixels.
- **The sort picker** is one row for "default" and one for each sort.
  - The chosen row is filled with the kind's `hot` colour and its text is in `pressed_text`. With the default order, "default" is
    the chosen row.
  - A chosen sort's row has a direction mark at its right, a 5 by 5 arrow: up for ascending, down for descending.
  - Pressing a row that is not chosen chooses it, a sort in its `first` direction. Pressing the chosen sort turns it round.
    Pressing "default" when it is chosen does nothing.
  - The content is 22 wider than the widest label.
- **A change** is a tick, an untick, "all" with something ticked, or a sort choice. The bar then:
  1. updates its two buttons and the open picker;
  2. **closes every open tooltip** (`tooltip.close_all()`, §3.13). A locked tooltip opened from a list row follows the row's
     position, and would show another item's data once the rows move;
  3. calls the caller's `on_change`, which shows the list again through `view`.

  Opening a picker is not a change and closes no tooltip.
- **One picker at a time,** in the whole UI: opening one closes the other. An open picker closes for:
  - its own button, or Escape;
  - a press on the map (`map_down`, §3.5), or a press on anything else in the UI that is not the picker itself. The press still
    does what it does;
  - a change of the game window's size;
  - its window closing, or its bar being destroyed.

  It stays open through a new economy revision: an open filter picker then shows the new boxes, at the same scroll. The
  events of an overflow packet (§3.5) close nothing. `main.lua` calls `listbar.update(update)` every frame, after the pointer
  dispatcher, for the presses and the size.
- **Escape** (§3.5) closes one thing a press, in this order: the newest tooltip that is not a label; else the open picker; else
  the top window. With nothing left it asked to close the app; since CK-297 it opens the pause menu (§3.15).
- **Hit keys:** every key the bar makes comes from `ui.key` with a short fixed prefix (`listbar_panel`, `listbar_box`,
  `listbar_sort`). A value, a label or a group key is data and is never part of a key: the host accepts only `[a-z0-9_]{1,48}`,
  and a label such as `base price` is not that (§3.13, CK-279).
- **The art:** the two icons and the two direction marks are grids in `assets/ui/theme/make_theme.py`, which writes
  `icon_filter.png`, `icon_sort.png`, `sort_down.png` and `sort_up.png`; its `--check` covers them. The checkbox is drawn from
  `white.png`. How they were made is in `docs/ui-art-provenance.md`.

**Which lists have a bar, and their choices.** The owner approved the table ("your table was fine, i approve"). "First" is the
direction a sort has when it is chosen.

| List | Sorts, in the picker's order (first) | Filter groups |
|---|---|---|
| ledger, places | name (a to z), people (most first), food (most first) | kind |
| ledger, pops | type (a to z), culture (a to z), people (most first), place (a to z) | type, religion, culture |
| location panel, market | name (a to z), price (highest first), base price (highest first), buy/sell (largest surplus first) | tag |
| location panel, pops | type (a to z), people (most first), food (most first), mood (highest first) | type |
| location panel, buildings | kind (a to z), positions (most first), wage (highest first) | kind |

- **The ledger** (`main.lua`, CK-295) has a bar on each tab, and its list is 19 pixels shorter.
  - **Places:** name is the place's name; people is its workers and dependents; food is its `food_days`; kind is the place's
    kind (in the shipped scenario monastery, ringfort, royal site and crannog). A place that shows no people and no food has no
    value for those two sorts, so it comes last.
  - The places tab's header row stays first. It is not sorted, filtered or counted.
  - **Pops:** type is the pop's kind, people its workers and dependents, and place the name of its place.
  - A row keeps its cells, its colours, its tooltips and the place it opens, wherever it is shown.
  - **The choices start again** when the ledger opens and when its tab changes. **They stay** across a new economy revision and
    a change of the game window's size.
  - After a change the list shows from its first row. A refresh for a new revision keeps the scroll.
- **The location panel** (`lib/location.lua`, CK-296) has a bar on each of its three tabs, in the panel's kind.
  - **The location tab:** the list is 19 pixels shorter. Only the market's goods rows are filtered, ordered and counted; the
    lines of figures and the market's header row stay above them.
    - name is the name the row shows, before it is shortened to fit; price is `price_milli`; base price is `base`; buy/sell is
      the balance bar's value (§3.13), and a good whose bar has none comes last.
    - tag is the good's tags. The boxes are the tags the place's goods carry, clothing, food, herd and light (tallow and beeswax, CK-728) among them. A good without a
      tag (herbs, for one) shows only while no box is ticked. The owner: "untagged goods simply not showing up on those
      filters unless 'all' is selected (or no filters are selected)".
    - The owner means to move the market to its own tab next milestone, and the buttons go with it: "for now you can place the
      buttons below the market".
  - **The pops and buildings tabs:** the bar shares the 19-pixel strip under the stack with the cards-or-rows selector, which
    stays at the left. The stack's height did not change.
    - Cards and rows show the same items in the same order.
    - Each card and row is still built with the item's index in `place.pops` or `place.buildings`, so its tooltips, and which
      row is open, name the same pop or building as before.
    - The rows look's header stays first and is not counted.
    - food is the pop's `food_days`, mood its `satisfaction`, and positions the building's `filled`.
    - A tick that no item passes shows no card (in rows, only the header) and a count of `0 of M`. The lines `no pops` and
      `no buildings` are still for a place that has none.
    - An open row that a tick hides is open again when it shows.
  - **The choices start again** when the panel opens, when its tab changes (by a click, or by a ledger pops row that opens the
    pops tab), and when the panel shows another place.
  - **They stay** across a new economy revision, a change of the game window's size, the same place shown again on the same
    tab, and a change of look between cards and rows.
  - After a change the pops or buildings stack shows from its top. The location tab's list keeps its scroll, cut to its new
    length, so the market stays in view.
- **The save list** (`lib/save_screen.lua`, CK-305) is the sixth list with a bar. Its sorts, its one filter group and its
  starting tick are in §3.23.
- **A known limit:** in a very narrow panel the count, and then the bar's buttons, can run under the selector's two buttons. It
  is disclosed, not designed for.
- **Not there:** remembering a choice, sorting by a click on a column heading, a search box, and keyboard use of a picker.
- **Tests,** all through the shipped scripts in the UI rig, with no window: `ui_link/listbar_tests.rs` (the module: the filter
  rule, the orders, the buttons, the count, both pickers, what closes one, the keys); `ui_link/location_tests/ledger.rs`
  (the ledger's two bars); `market_table.rs`, `cards.rs`, `rows.rs` and `selectors_tabs.rs` beside it (the location panel's
  three); and `ui_link/group_tests.rs`
  (`escape_closes_the_top_tooltip_then_the_open_list_bar_picker_then_the_top_window_one_each`).

### 3.15 The pause menu (accepted, CK-297)

Escape, with nothing left to close, opens the **pause menu**: a small window in the middle of the screen, over a backdrop that
dims the game. Before CK-297 that press ended the run. The owner asked for it on 2026-11-13, as the first step of UI polish
item 3 (the game menu): "ok pause menu with buttons for resume, settings, glossary, save/load, and quit to desktop."

- **The records** are `owner-direction-game-menu-manager-r1.md` and `owner-direction-game-menu-designer-r2.md` to `-r6.md` in
  `.pipeline/coordination/ui-polish-design/`. The look the owner chose is look A of `mockups/game-menu-r2.html` there, and it
  uses no new art (`game-menu-provenance-r1.md`). The spec is `runtime-m55/ck297-spec.md` (sha256 `ef260486…`).
- **One module,** `scripts/ui/lib/menu.lua`, is the menu, its backdrop and the Escape rule. `main.lua` gives it the view's size.
  - `menu.open(view)` opens it, `menu.close()` closes it, and `menu.is_open()` says whether it is open.
  - `menu.close_request(source, view)` answers the game window's close request, and `menu.relayout()` follows a change of the
    view's size.
  - `menu.LABELS` is the five labels in order, and `menu.current()` gives a test the open menu's parts.
  - **Since CK-326** `menu.opens()` returns how many times the menu has opened. A call that only raises an open menu is
    not counted. The fullscreen key reads it (§3.17).

Lengths below are in UI pixels.

- **What opens it.** `main.lua` answers every close request with `menu.close_request(source, view)`.
  - **Escape** (source `"key"`) first does what it did before, through `window.close_request` (§3.5): it closes the newest
    tooltip that is not a label, else the open list-bar picker, else the top window, one thing a press, and declines. Only
    with nothing left to close does it open the menu, and it declines then too. So Escape never ends the run.
  - **The game window's close button** (source `"button"`) is accepted as before, with the menu open or not: the run ends.
  - **Nothing else opens it.** There is no menu button on the screen. The owner chose "Escape last" over a button on the time
    bar.
  - **Without a scenario** there is no `game` table. The menu opens all the same and makes neither game call. Its
    "save / load" button is then greyed (below).
- **The window** is a library window (`lib/window.lua`) of kind `window`, titled "Menu".
  - It is `fixed`, so it has no close button, and it is not draggable. Its title bar has no action. The owner chose no close
    button ("No x") and "Centred, fixed".
  - It is centred in the view when it opens, and `menu.relayout()` centres it again when the view's size changes. `main.lua`
    calls that after its other relayouts. It also centres an open settings window (CK-301, §3.18), glossary reader
    (CK-300, §3.20) or save/load screen (CK-305, §3.23) again.
  - **At most one.** `menu.open` on an open menu only raises it and returns the same window. It pauses nothing again.
- **The five buttons** are a column that is the window's whole content, in this order: "return", "settings", "glossary",
  "save / load", "quit to desktop".
  - All five have the same width: the widest label's `font.layout` width, plus the button's own 4 of padding, plus 16. Each is
    15 tall, with its text centred.
  - There are 3 pixels between two buttons, and 9 above "quit to desktop".
  - "save / load" is one button, the owner's choice over two.
- **The greyed button.** A button whose screen was not built yet was an inactive button (below). Its text is in `dim` and
  its outline in `track`. It has no hover or pressed look, and a press on it does nothing. The owner chose greyed buttons
  over hidden ones, and this look ("G1: dark outline") over a red outline.
  - **"settings" was greyed** until CK-301. It now opens the settings window, or raises it when it is open (§3.18).
  - **"glossary" was greyed** until CK-300. It now opens the glossary reader, or raises it when it is open (§3.20).
  - **"save / load" was greyed** until CK-305. It now opens the save/load screen, or raises it when it is open (§3.23).
  - **Without a game "save / load" is still greyed:** a run with no scenario has no `game` table and nothing to save or
    load (`lib/menu.lua`, `greyed`). In a run with a game all five buttons are live.
- **The backdrop** dims everything behind the menu and takes the pointer.
  - It is one quad of the theme's white texture over the whole view, tinted with the colour `body` at alpha one half.
  - It is in a group of its own, made when the menu opens and before the menu's window. So it is above every bar and window
    that existed then, and below the menu. The tooltip overlay stays above both (§3.13).
    - **Since CK-301 the window library keeps it there.** The menu names the group to it (`window.set_modal_backdrop`), and a
      window made or raised while the menu is open, other than one the menu opens, is put under the backdrop (§3.18).
  - **It is a hit region** over the whole view, under a key from `ui.key("menu_backdrop")`. Its widget takes every press, drag,
    scroll and hover and does nothing with them. So none of them reaches the map, a bar or a window behind it, and the map's
    hover is suppressed as it is over any hit region (§3.5).
  - `menu.relayout()` fits the quad and the hit region to the view's new size.
  - The owner chose "Pauses and blocks".
- **Pausing.** `menu.open` calls `game.pause()` (§3.6). A running game pauses with the reason `player`, and a game that is
  already paused, for any reason, is left as it is. This holds when a `game_time` is still on its way to the UI, for example
  after Space pressed just before Escape, because the simulation decides from its own state.
- **The game's keys do nothing while the menu is open.** `menu.open` calls `game.set_modal(true)`, and closing the menu calls
  `game.set_modal(false)`.
  - **The block names sixteen actions** (`BLOCKED_ACTIONS`, `apps/codekarl/src/game/controls.rs`) and nothing else:
    `time_pause`, `time_speed_1` to `time_speed_5`, `time_faster`, `time_slower`, `game_quicksave`, `game_quickload`,
    `map_pan_left`, `map_pan_right`, `map_pan_up`, `map_pan_down`, `map_zoom_in` and `map_zoom_out`.
  - **It is not a rule about keys.** The owner: "all ignored, but not as a rule, later we will have a grave key shell that will
    still need to work, only the game keys can be ignored". `close` (Escape) and every action not on the list still arrive.
  - **How:** the block is one flag in `SimControls`, off at the start of a run. Each input tick (§3.12) reads it
    (`ui_link.rs`, `key_block`). While it is on, the map and the simulation are given the tick's input without the blocked
    actions: none of their transitions, and each one not held, not pressed and not released. So a held arrow key stops
    panning the map and a speed key sends no control.
  - **The UI still gets everything.** The input kept for `frame_update` is not filtered, so a script still sees those actions.
  - **Only key actions are blocked.** `game.control(name)` from a script still sends its control.
  - **Since CK-326 the fullscreen key is held back as well, but not by this block.** `window_fullscreen` is not on the
    list and reaches the UI like any action. `lib/fullscreen_key.lua` ignores its press while the menu is open (§3.17).
  - **Since CK-335 the debug layer's key acts all the same.** `debug_layer` is not on the list, and the application
    reads its press from the tick's input before the block filters it (§3.24). So F3 shows and hides the debug line
    with the menu open.
  - **When it starts.** The block acts from the first input tick after the UI's call. A game key pressed in a tick before that
    one still acts.
  - **A gesture already under way ends.** The first tick that sees the block on ends the gesture someone had captured, as a
    focus loss does (§3.5): a map drag ends and a pressed widget gets `cancel`. The rest of that press reaches nobody. This
    happens at every opening, not only the first of a run.
- **"return" and Escape close it, and the game stays paused.**
  - "return" closes the menu's window. Escape with the menu open closes it too, as the top window. An open settings
    window (CK-301), glossary reader (CK-300) or save/load screen (CK-305) is above it, and Escape closes that one first
    (§3.18, §3.20, §3.23).
  - Either way the window's `on_close` takes the backdrop away (its quad, its group and its hit region) and turns the key block
    off. It sends no control, so the game is paused afterwards, whether or not it was running before the menu opened. It
    first closes the settings window, the glossary reader and the save/load screen, when one is open.
  - Space or the time bar's play button resumes it, as before.
  - A second Escape, with nothing open, opens the menu again.
  - The owner: "resume should be replaced by return, and return should return us to the game, but leave it paused, whenever we
    pause with escape it stops the game timer to paused, and when we return it maintains the pause."
- **"quit to desktop"** calls `window.close()` at once: the run ends. The menu asks nothing and saves nothing. The owner chose
  "Quits at once" over a confirmation.
- **Unchanged:** the time bar, the ledger and its bar, the map-mode bar, the location panel and the Help window. The Help
  window's text still reads `esc: close window`.
- **The button library** (`lib/button.lua`) has two new things, which the menu uses.
  - **A width:** `button.new{…, width = points}` makes a text button at least that wide, with its text centred. It never
    makes one narrower than its text needs, and it holds when `set_text` changes the text. On an icon button it is an error.
  - **An inactive state:** `button.new{…, inactive = true}` starts a button greyed, and `button:set_inactive(true or false)`
    greys it or makes it live again.
    - **The look:** the fill of its kind as before, the outline in `[colour] track` (`#3a3326`) and the text or icon in
      `[colour] dim` (`#9a927e`), whatever the pointer does and whether or not it is selected.
    - **A press does nothing:** nothing is pressed and nothing is clicked. A press under way when the button is greyed is let
      go without a click.
    - **It keeps its `on_click`,** so making it live again needs nothing else.
    - **It is not functional** (`button:functional()`, §3.13) while inactive, so a press on it closes the open tooltips as a
      press on a panel's body does.
  - A button made without these options is sized and behaves as before.
- **Not there:** the main menu and the loading screen; a confirmation before quitting; a menu button on the screen. Key
  rebinding came with CK-310, in the settings window (§3.18), and what "save / load" opens with CK-305 (§3.23).
- **Tests,** none with a window or the GPU:
  - `apps/codekarl/src/ui_link/menu_tests.rs` runs the shipped `lib/menu.lua`, `lib/window.lua` and `lib/button.lua` in a UI
    VM over the real `render` API and the real input path. Ten of its tests cover the Escape order, the window and its
    buttons, one menu at most, the resize, the backdrop, the pause-only control, "return" and Escape, quitting, the greyed
    button (since CK-305: every button live with a game, and "save / load" greyed without one) and the two button
    options. It has forty-five more for the settings window, thirty-three of them for the input tab (§3.18). The
    save/load screen's own tests are in `ui_link/save_screen_tests.rs` (§3.23).
  - `ui_link/input_tick_tests.rs` has the key block at the tick: each of the sixteen actions stopped at the map and the
    simulation with the rest left alone, a held map key, a press in the tick before, and a captured drag ended at a first
    and at a second opening.
  - `game/tests/presses.rs` has the list of blocked actions and the filtering, and `game/tests/core_behaviour.rs` the
    pause-only control from a running game and from each paused state.
  - **The two shipped UI cases** (`app.ui-witness`; `apps/codekarl/tests/support/time_bar.rs` and `places_list.rs`) used to end
    their run with a last Escape. That Escape now opens the menu, so each case then calls the menu's own "quit to desktop"
    action.

### 3.16 The scroll bar (accepted, CK-299)

Everything that scrolls rows of its own shows a thin bar at its right edge while its content is taller than its view: the
scroll list (`lib/list.lua`), the card stack (`lib/cards.lua`) and a list bar's picker with more rows than fit (§3.14). The
owner asked for it with the glossary reader (UI polish item 3) and chose:

- "Wheel + scroll bar": "Also a thin scroll bar beside the list showing where you are (a new control)";
- the look "B2: grey thumb": "The same dark track, a grey thumb, lit cream while hovered or dragged";
- "Every scrolling list": "Built once in the shared list widget, so every list that scrolls gets it, shown only when the list is
  longer than its view."

The option texts are ck-designer-1's and the choices are the owner's (`owner-direction-glossary-reader-designer-r1.md` and
`-r2.md` in `.pipeline/coordination/ui-polish-design/`; the picture is `mockups/glossary-reader-r2-b2-scale1.png` there).

Lengths below are in UI pixels.

- **One module,** `scripts/ui/lib/scrollbar.lua`, is the bar. `scrollbar.new{window, owner}` makes one, hidden. Its owner gives
  it three functions, `scroll()`, `set_scroll(pos)` and `wheel(event)`; calls `bar:update(view, content, scroll)` when the
  view, the content or the scroll changed; and calls `bar:place(x, y, content_clip)` when its place or the window's content
  clip did.
- **The look:** a track 3 wide and as tall as the view, in the theme's `track`, and on it a thumb of the same width in `dim`, or
  in `text` while the pointer is over it or it is dragged. Both are plain rectangles of `white.png`
  (`docs/ui-art-provenance.md`).
- **Shown only while the content is taller than the view.** A bar that is not shown has no quad and no hit region.
- **The thumb.**
  - Its length is the shown share of the content, view × view ÷ content, rounded to a whole pixel, at least 9 and never
    longer than the view.
  - Its top is travel × scroll ÷ the greatest scroll, rounded to a whole pixel, where the travel is the view less the thumb.
  - A view too short to give the thumb any travel has a thumb that fills the track.
- **Use.**
  - Dragging the thumb keeps the point that was grabbed under the pointer, clamped to the ends.
  - A press on the track above or below the thumb moves one view that way.
  - The wheel over the bar scrolls its owner.
  - A drag ends at the release, at a `cancel`, at a pointer overflow (§3.5), and when the bar goes or is destroyed.
- **Hit regions.** The bar has a group of its own that does not scroll, above its owner's rows. Its two keys come from `ui.key`
  (`scroll_track` and `scroll_thumb`): the thumb's region is the thumb, and the track's are the parts above and below it, so the
  two never overlap. A bar whose view the window's content clip has cut away has none. Both are functional widgets (§3.13).
- **The width contract.** While the bar shows, the rows stop 2 short of the track, so a row is 5 narrower than the view
  (`scrollbar.RESERVE`). `scrollbar.row_width(width, view, content)` gives that width.
  - **The list** draws its hover and pressed fills and its rows' hit regions that wide. It cannot move the cells its caller
    laid out, so a caller that lays out columns asks `list.row_width(width, rows, count)` first. The bar appears or goes only
    in `list.new` and `list:set_items`, never in a scroll.
  - **The card stack** gives each item's `draw` the row width, and each item's hit region is as wide. The bar appears or goes
    only when the items change, and `set_items` then draws every item again at the width it has.
  - **A picker** whose rows overflow is 5 wider, growing to the left, with the bar in that room (§3.14).
- **In the game:** the ledger's two tabs and the location tab's list lay their columns out at `list.row_width`
  (`main.lua`, `lib/location.lua`), and the pops and buildings stacks draw their cards and rows at the stack's row width.
  `location.min_width()` is now the larger of what holds the title bar's tabs and close button and 59 pixels, which holds the
  market's columns beside the bar.
- **The tooltip's own scroll bar** (§3.13) is older and is not this module.
- **Tests,** through the shipped scripts in the UI rig, with no window: `ui_link/scrollbar_tests.rs` and `ui_link/list_tests.rs`.

