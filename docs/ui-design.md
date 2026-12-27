# UI windows and panels: design (milestone 8)

> **Status:**
> - the owner approved the slice plan on 2026-11-07 ("start");
> - ck-reviewer-1 approved the design (`.pipeline/coordination/m8-design/ui-design-review-2-ck-reviewer-1.md`).
>
> This is the design-session draft r8 (SHA-256 `c0b59fad…a93a`), with the owner's answers recorded below and the revision history marked
> historical. Slices become issues one at a time, each with its own reviewed spec.
>
> **Labels:**
> - **Firm:** the owner's direction.
> - **Proposal:** the design, approved for slicing. Each slice spec may refine it.
>
> **Basis:** every "exists" claim cites the accepted tree as of CK-205 (2026-11-07). Author: ck-designer-1 (Claude, Class S).
>
> **Delivered.** Milestone 8 is accepted: slices 0 to 7 as CK-206 to CK-212 and CK-215 to CK-217, the owner's follow-up (clickable
> speed boxes and the places dropdown) as CK-219, and fixes and guide findings in CK-213, CK-214 and CK-218 to CK-223. The look (owner
> Q1) was mocked up from the owner's description (`m8-design/look-mockup-r1` to `r5`) before the theme slice, CK-216. Where a slice
> spec refined this design, the spec and the accepted code win over this text. "Proposal" below now means "the approved design as
> sliced".
>
> **Since milestone 8.** Milestone 9 added, with the same widgets and theme (`docs/economy-design.md` §3.11 and §3.22):
> - **the location panel:** a window filling the left third of the screen with the selected place's economy, in three tabs (location,
>   pops and buildings) shown as title-bar buttons. Its tab widget, `scripts/ui/lib/tabs.lua`, is the one new widget. A map click or a
>   ledger row shows that place in the panel. Since CK-328 the first tab is labelled with the place's name, and the window
>   draws no title beside it; since CK-339 the tabs start at the left of the title bar (both below);
> - **the map-mode bar:** three icon buttons in one row, centred at the bottom of the screen and independent of the other panels (owner,
>   2026-11-10, CK-255), for the stockpile, yield and elevation map modes. They call
>   `game.set_map_mode`; the button of the mode showing is selected, and pressing it turns the mode off.
>
> **The owner's UI feedback (2026-11-10, after running the accepted game; `.pipeline/coordination/m9-design/owner-feedback-ui-r1.md`).**
> Accepted as CK-255 to CK-260; the owner's decisions are in the `owner-direction-*` files named below, in the same folder:
> - **The ledger** (CK-258; `owner-direction-ui-ledger-lists-r1.md`) replaces the places bar and its dropdown:
>   - closed (the start), it is a bar at the top right with two icon buttons, **locations** (a round tower) and **pops** (a figure);
>   - either button opens the **ledger**, a window titled "ledger" docked on the right third of the screen, from the top margin to the
>     bottom, with the two icons as tabs in its title bar and a close button that returns to the bar;
>   - **locations** lists every place in file order in columns (name, people, food in days); **pops** lists every pop at every place
>     (its type's colour stripe and icon, type and culture, people, place). A row shows that place in the location panel, a pops row on
>     its pops tab. Long names are cut on whole characters with "..". Since CK-295 that order is the default one, and each tab has
>     a list bar that filters and sorts it (§3.14);
>   - list items can have cells (`lib/list.lua`), and the pop-type colours and the dim text colour are `[colour]` keys of
>     `assets/ui/theme.toml` (`pop_peasant`, `pop_clergy`, `pop_labourer`, `dim`; since CK-763 also `pop_noble`, a violet). Labelled hover tooltips on the icons come next milestone.
> - **Pops and buildings as list elements** (CK-259; same record): the location panel's pops and buildings tabs show **cards** (the
>   default) or **rows**, switched by two icon buttons at the bottom of the panel; one choice covers both tabs of every place for the
>   session. A pop card has its type's colour stripe and icon, headcount, culture and religion, workers, dependents and trend, bars for
>   food, employment and the three needs, mood, and its housing and crowding; a building card has its icon, methods, wage, housing,
>   staffing and store bars, and herds. A row is one line, and clicking it opens its details beneath. Both looks use the new scroll view
>   `lib/cards.lua` (items of their own heights, clipped like a list). The location tab keeps its text lines.
>   Since CK-308 the choice is the `[ui] list_look` setting, kept between runs (below).
> - **Window size and UI scale** (CK-257 and CK-256; `owner-direction-ui-size-r1.md`, `owner-direction-window-resizable-r1.md`,
>   `owner-direction-window-resize-behaviour-r1.md`): the game window opens at its minimum, **1280×800 screen pixels**, and can be
>   resized and made full screen (macOS standard: the green button or Control-Command-F). The UI and map lay out again when a drag ends.
>   The **UI scale** (§3.3) follows the window. See `docs/window-design.md` for the window itself.
>   Since CK-308 it opens at the resolution the player set, and since CK-312 it has three window modes (both below).
> - **Superscripts** (CK-260; `owner-direction-superscript-r1.md`): the font has 3×5 superscript digits and signs (⁰–⁹, ⁺, ⁻), drawn
>   high, and subscript digits (₀–₉), drawn low, so text such as "m²" draws without markup (§2.4).
>
> **The UI polish round (2026-11-11; records in `.pipeline/coordination/ui-polish-design/`).**
> - **Goods icons** (CK-267; `owner-direction-goods-icons-r1.md` to `-r3.md`): each of the 22 goods has a full-colour 9×9 icon with no
>   outline and no tile (the owner: "A: no outline", "9×9 inline is right", then "Good, all 22 approved"):
>   - **the art** is drawn as letter grids in `assets/ui/goods/make_goods.py`, which writes the PNGs beside it; `--check` fails when an
>     image differs from the art or is missing. A test checks that its goods are exactly those of `assets/game/economy.toml`;
>   - **in the prices list** of the location tab the icon replaces the good's name: a line is the icon, then the price and its base in
>     brackets;
>   - **on herd lines** (cattle, pigs, sheep): on a building card each herd's head count and maximum follows its icon; in a building
>     row's details each herd has a line with its icon;
>   - **the fixed list:** `scripts/ui/lib/location.lua` names the goods that have icons (`GOODS_WITH_ICONS`), and a good not on it kept
>     its name line, so a good added later still read without an icon file (since CK-287 it gets the unknown good icon, below). The
>     same test checks that this list equals the generator's. Since CK-638 the list, the aliases for goods that share an icon and the
>     production method icons' names are in `scripts/ui/lib/goods_art.lua`, which the location tab, its detail panels and the
>     expedition panel share. Every shipped good and production method now has an icon or a named alias, and a test checks it;
>   - **a list item's icon** (`lib/list.lua`) is either a theme icon tinted with a colour (`{name = ..., colour = ...}`, 9×11) or an image
>     drawn untinted (`{image = "goods/oats"}`, 9×9, from `assets/ui/`). Giving both, or neither, is an error.
>
>   With the names gone from the prices list a good is known by its icon alone until labelled hover tooltips arrive, which the owner
>   put in this round ("Yes, this round"). More goods come later, with merchants ("Later, with merchants").
> - **Two smaller fonts** (CK-268; `owner-direction-tooltips-r1.md` to `-r4.md`): the owner asked for "small and compact text" in
>   tooltips, chose font B and wanted font C supported "for certain circumstances", and approved both as drawn ("Both approved"). They
>   are the fonts **small** (a 9-row box) and **tiny** (an 8-row box), beside the standard 11-row font. A text line names its font
>   (§2.4). Tooltips draw with small, and with tiny where a span asks for it (CK-270, §3.13). How the glyphs were made is in
>   `docs/ui-art-provenance.md`.
> - **Middle and right mouse buttons** (CK-269; `owner-direction-tooltips-r1.md`, and `-r3.md` answer 7: "In this topic"): the
>   window now passes presses and releases of the middle and right buttons to the UI, as `button_down` and `button_up` events (§2.6,
>   §3.5). A middle press locks a tooltip when `[ui.tooltips] lock = "middle_mouse"` (CK-270, §3.13); nothing else acts on them.
>   The map never gets them.
> - **The tooltip system** (CK-270; `owner-direction-tooltips-r1.md` to `-r5.md`, `-manager-r3.md` to `-r5.md`, `-designer-r9.md` and
>   `-r10.md`; §3.13): one module, `scripts/ui/lib/tooltip.lua`, now shows every tooltip.
>   - **Delay and lock:** a tooltip opens when the pointer has rested on its target for 0.3 s. After a further 1.0 s there it **locks**,
>     shown by a yellow-orange bar filling along its bottom edge. The owner asked for three lock types, "disabled, middle mouse, and timer".
>     They and the two times are settings, `[ui.tooltips]` in the configuration file.
>   - **Nesting and closing:** a locked tooltip stays when the pointer leaves, and its linked words and numbers open tooltips of
>     their own. The owner: "escape should clear one nested tooltip at a time but clicking away should clear them all". A click on a
>     working control closes none.
>   - **Shared definitions and the glossary:** content comes from one definition per class of information (the owner: "one
>     definition called in two different ways"). Words with an entry in the new glossary, `assets/ui/glossary.toml`, are light blue
>     and open an explanation.
>   - **The look:** every number is green and a title is dark gold. Content of more than 12 lines scrolls inside the tooltip.
>   - **The map's press:** the UI now also hears a left press on the map, as a `map_down` event (§3.5).
> - **The glossary's entries** (CK-273; `owner-direction-tooltips-designer-r12.md` to `-r16.md`): `assets/ui/glossary.toml` now holds
>   its **92 entries**, the text the owner approved in five groups (`glossary/glossary-r1.toml`, sha256 `75ae9a2f…`). They explain the
>   game's concepts and name every good, production method, culture and religion of the game data. A change to an entry's text
>   is a data change that needs the owner's approval (§3.13).
> - **The location tooltip** (CK-275; `owner-direction-tooltips-manager-r3.md` and `-r4.md`, `-designer-r6.md` to `-r10.md`; §3.13):
>   hovering a place on the map now shows its name, population, majority culture and religion, usable land, and the value produced
>   and consumed last month. The owner: "mousing over a location should give basing info on a location". Each number opens its
>   breakdown and each word its glossary explanation. The content is seven shared definitions in the new
>   `scripts/ui/lib/classes.lua`: `location`, `population`, `cultures`, `religions`, `land`, `produced` and `consumed`.
> - **Label tooltips** (CK-271; `owner-direction-goods-icons-r3.md`: "Yes, this round"; §3.13): every icon button and the speed boxes
>   have a one-line label, and a shortened tab shows its full label. In the location tab a price row shows the good's name with its
>   price and base, so a good is no longer known by its icon alone, and a herd's icon shows its species. List rows can now have a
>   tooltip without being selectable (`lib/list.lua`, `tooltips = true`).
> - **The price breakdown** (CK-272; `owner-direction-tooltips-r2.md` to `-r4.md`; §3.13): in a price row's tooltip the price opens
>   a nested tooltip with the good's price, its base price, and the units bought and offered in the place's latest daily price step.
>   The owner chose breakdowns for **"Prices"** this round, in the **"Shorter"** form. The engine now keeps each place's daily buy
>   and sell orders for this; they are not saved (`docs/economy-design.md` §3.16).
> - **Tooltips on the bars, the ledger, the location tab and the window title** (CK-277; §3.13): the date and the map-mode buttons
>   show glossary explanations. In the ledger and on the location tab every word opens its explanation and every number its
>   breakdown, cell by cell, and the location panel's title shows the location tooltip (since CK-328 its first tab does;
>   below). Seven more shared classes serve them
>   (`pop_size`, `place_food`, `housing`, `crowding`, `building_land`, `storage`, `overflow`).
> - **Tooltips on the pop and building cards and rows** (CK-278; §3.13): every field of a pop or building card, of a row and of an
>   open row's details shows its explanation or its breakdown: a pop's food by good, its jobs, housing and crowding, and a
>   building's staff, store, herds and the wage of its last twelve months. Eight more shared classes serve them (`pop_food`,
>   `jobs`, `pop_housing`, `pop_crowding`, `staff`, `store`, `wage`, `herd`).
>
>   That completes the tooltip topic: CK-268 to CK-278 are accepted.
> - **A crash fixed** (CK-279, 2026-11-13, reported by the owner running the accepted game): locking a tooltip that had a link or a
>   term ended the run, about 1.3 s after the pointer rested on a map place with the default settings. The hit key of a link or
>   term held a `:`, which `render.set_hit` refuses, and the UI-rig tests did not catch it because their stand-in for `set_hit`
>   accepted any key. Those keys are now short, valid and bounded, and the stand-in applies the real key rule (§3.13).
> - **Term and number colours in the panels** (CK-280; `owner-direction-colours-manager-r1.md` to `-designer-r7.md`; §3.7): the
>   ledger, the location tab, the cards, the rows and the time bar's date now use the tooltip's colours. A word that opens a glossary
>   explanation is light blue and every number is green. On a highlight fill a number is purple instead: dark `#663069` on the
>   location panel's cyan, light `#d4a8d7` on the red of a hovered or pressed ledger row. There is no good or bad colour: the
>   theme's `good` is removed. Lists opt in with `numbers = true`.
> - **A strict UI test rig** (CK-281; `owner-direction-ui-tweaks-manager-r1.md`: "fix the tests to make the stand-ins strict.";
>   §3.10): the rig's `render` and `texture` stand-ins now call the real host functions, so a call the real renderer refuses fails
>   in the tests too. Nothing the player sees changed.
> - **Numbers past a limit are red** (CK-283; `owner-direction-ui-tweaks-manager-r1.md` and `-designer-r2.md`; §3.7): crowding over
>   100%, housing occupants over capacity, storage and a building's store over capacity, building land over its limit, and any
>   overflow loss are drawn in `#f66155`, in the panels and in their tooltips. On the location panel's light fills the colour is
>   `#4b0b06`. A number exactly at its limit stays green.
> - **The building card's words** (CK-284; `owner-direction-ui-tweaks-manager-r1.md` and `-designer-r2.md`; §3.13): the card's
>   `staff` and `store` are now `positions` and `storage`, light blue words that open their glossary explanations. Their bars get
>   shorter to make room, and on a card too narrow for everything the line drops its bars, then `storage`, then the count, never
>   cutting a word. The open building row and the rows header use the same words.
> - **Closing the window with a tooltip open** (CK-285, from the owner's report; §3.4 and §3.13): it no longer ends the run as
>   failed. The group calls and `render.set_hit` now end with the quad calls, when the resource service closes, not when the
>   scene is detached at the end of the window loop. The tooltip's overlay is kept on top through `lib/ui.lua` where groups are
>   created or raised, so an idle update with a tooltip open makes no scene call.
> - **The market view** (CK-282; `owner-direction-ui-tweaks-manager-r1.md` and `-designer-r2.md`; §3.13): the prices on the
>   location tab are a table with a header: each good's icon and name, its price, its base price and a **balance bar**. The bar
>   fills left in blue (`#4a7fd6`) when more is bought than offered and right in orange (`#d9702b`) when more is offered, from the
>   place's latest daily orders. The goods' names are back beside their icons. List rows can now carry a bar (`lib/list.lua`).
> - **The unknown good icon** (CK-287; `owner-direction-ui-tweaks-manager-r3.md` and `-designer-r5.md`; §3.13): a good or a herd's
>   species without its own icon is drawn with a 9×9 sack carrying a question mark, `assets/ui/goods/fallback/unknown.png`. The
>   owner: "goods without icons would get this icon (a questionmark over a ambiguous looking good)", then "i approve the sack".
>   - Such a good is now an ordinary row of the market table, and its name is a glossary term only when the glossary has an entry
>     for it.
>   - One function chooses the image, for the market rows and for herds, and the fixed list still decides which goods have their
>     own icon.
>   - All 22 goods and the three herd species have their own icon and a glossary entry today, so nothing the player sees changed.
>   - The art's record is in `docs/ui-art-provenance.md`.
> - **Labels never lock** (CK-286; `owner-direction-tooltips-manager-r17.md`; §3.13): a one-line tooltip that only names a control
>   is now its own kind, a **label**. The owner: "these sorts of simple descriptor tooltips should not be lockable, the yellow bar
>   shouldnt appear, they should be a different new type of tooltip."
>   - The buttons' and tabs' labels and the speed boxes' are labels: they open after the same delay, never lock, show no lock bar
>     and let a press through to the control under them.
>   - A tooltip that explains a word or breaks down a number locks as before, the map-mode buttons' and the date's among them.
>   - **No coloured number in a label** (CK-289, 2026-11-13; `owner-direction-round-end-manager-r1.md`): a label's line is drawn
>     wholly in the tooltip text colour, so the 3 of `speed 3` is no longer green. The owner: "numbers in labels are green, but i
>     would think we shouldnt have this".
> - **Filter and sort on every list** (CK-294 to CK-296, 2026-11-13; `owner-direction-lists-designer4-r1.md` to `-r5.md`; §3.14):
>   every list has two small icon buttons under it at the right, **filter** and **sort**. The owner: "i want two small buttons at
>   the bottom right side of lists, the filter button with a filter icon, and the sort button with an arrow down icon".
>   - **Each button opens a picker,** a small panel of choices for that list: checkboxes for the filter, a list of orders for the
>     sort. The owner named them: "these should not be called popups, popups will be a real feature we add in the future".
>   - **The filter** starts with nothing ticked and everything showing; a ticked box shows only the rows that match it, and a
>     count such as `10 of 94` appears beside the button. One "all" button clears the ticks.
>   - **The sort** starts in the data's own order, named "default". Choosing an order uses its first direction (text a to z, numbers
>     largest first), and choosing it again turns it round.
>   - **Which lists:** the ledger's places and pops (CK-295), and the location panel's market, pops and buildings (CK-296). The
>     market filters by the goods' tags, food, clothing and herd, which came with CK-294 (`docs/economy-design.md` §3.1).
>   - **Nothing is remembered:** the choices start again each time a list is brought up. The owner: "dont save it, just reset it
>     everytime the list is brought up".
>   - **Escape** closes an open picker before it closes a window (§3.5).
>   - One new module, `scripts/ui/lib/listbar.lua`, does all of it; the list and card widgets did not change. The art's record is
>     in `docs/ui-art-provenance.md`.
>
>   That completes UI polish item 2, the lists.
> - **The pause menu** (CK-297; `owner-direction-game-menu-manager-r1.md` and `-designer-r2.md` to `-r6.md`, dated 2026-11-13 and
>   2026-11-14; §3.15): Escape with nothing left to close now opens a menu, and no longer ends the game. The owner: "ok pause menu
>   with buttons for resume, settings, glossary, save/load, and quit to desktop".
>   - **The menu** is a window titled "Menu" in the middle of the screen, over a backdrop that dims everything behind it by
>     half. It has five buttons: "return", "settings", "glossary", "save / load" and "quit to desktop". "settings",
>     "glossary" and "save / load" were greyed, and did nothing, until CK-301, CK-300 and CK-305 built their screens
>     (below).
>   - **It pauses and blocks:** opening it pauses the game. While it is open the pointer reaches nothing behind it, and the
>     game's own keys (time, quicksave and quickload, the map's keys) do nothing.
>   - **"return" and Escape** close it and leave the game paused. The owner: "return should return us to the game, but leave it
>     paused".
>   - **"quit to desktop"** ends the game at once, with no question. The game window's own close button still ends it too.
>   - **For scripts:** the button library has a width option and an inactive (greyed) state, and the game API has
>     `game.pause()` and `game.set_modal(on)` (§3.6).
>
>   That is the first step of UI polish item 3, the game menu.
> - **A scroll bar on every scrolling list** (CK-299, 2026-11-14; `owner-direction-glossary-reader-designer-r1.md` and `-r2.md`;
>   §3.16): a list, a card stack and a picker with more rows than fit now show a thin bar at their right edge while their
>   content is taller than their view. The owner chose "Wheel + scroll bar", the look "B2: grey thumb" and "Every scrolling
>   list".
>   - The thumb can be dragged, a press on the track moves one view, and the wheel works as before.
>   - While the bar shows, the rows are 5 pixels narrower. One new module, `scripts/ui/lib/scrollbar.lua`, is the bar.
> - **A list may choose its starting ticks** (CK-304, 2026-11-14; `owner-direction-save-load-designer-r2.md`; §3.14): the rule
>   that every list starts with nothing ticked is retired. The owner: "that rule is not applicable anymore". `listbar.new` takes
>   the boxes ticked at the start. With none given a bar still starts with nothing ticked, as the five lists of CK-295 and
>   CK-296 do. Since CK-305 the save list is the first that gives some (below).
> - **The settings file** (CK-298, 2026-11-14; `owner-direction-settings-designer-r1.md`; §3.17): the player's settings are kept
>   in `settings.toml`, which overrides the configuration file. The UI VM's `settings` table can set and reset the three tooltip
>   settings and the three map settings; a change acts at once and is written. Since CK-301 the settings window uses
>   those calls. Since CK-307 and CK-309 the file also holds the graphics settings and the player's key bindings (below).
> - **Named saves and unsaved changes, for scripts** (CK-302 and CK-311, 2026-11-14; `owner-direction-save-load-designer-r1.md`
>   and `-r2.md`; §3.6): the game API lists, writes, loads and deletes named saves, and the game knows whether it has unsaved
>   changes. The location panel's look buttons and the map-mode buttons now tell it of a change. Since CK-305 the save/load
>   screen uses them (below; `docs/places-time-design.md` §5.3).
> - **Exact modifiers** (CK-315, 2026-11-14; `owner-direction-game-menu-manager-r9.md` and `-r10.md`): a key binding fires only
>   with exactly its modifiers, so Escape with Shift held closes nothing and opens no menu (`docs/scene-design.md` §10.1).
> - **The settings window** (CK-301, 2026-11-14; `owner-direction-settings-designer-r1.md` to `-r4.md` and
>   `owner-direction-settings-manager-r7.md`; §3.18): the pause menu's "settings" button now opens a window titled "Settings",
>   above the menu. The owner: "i think i want a tabbed window".
>   - **Three tabs** in a column down its left side: general (the three tooltip settings), map (the three map settings) and
>     input (the keys in force; read-only until CK-310, below). A slider or a choice acts at once and is written to the
>     settings file (§3.17), and "defaults" resets the tab that shows.
>   - **Since CK-308 there are four:** graphics is the second (below).
>   - **Its "x" or Escape** closes it and leaves the menu open and the game paused.
>   - **For scripts:** `button.flow` lays out a row of buttons that wraps, and a window made with `modal = true` is above the
>     menu's backdrop. Every other window now stays under the backdrop while the menu is open.
>   - **CK-318** (2026-11-14) gave the general tab's first slider its "show delay" label, which CK-301 had left out, and
>     put every slider where the mock-up draws it.
> - **Typed text, for scripts** (CK-314, 2026-11-14; `owner-direction-settings-designer-r3.md`; §3.19): a widget can now be
>   typed into. `window.set_text_input(on)` turns typing on, each update then carries the characters and edit commands typed,
>   and `scripts/ui/lib/typing.lua` gives them to the one widget that is editing. Only the Cocoa window gives typed text. The
>   number field (CK-306, below) is the first widget that uses it.
> - **The glossary reader** (CK-300, 2026-11-14; `owner-direction-glossary-reader-designer-r1.md` and `-r2.md`; §3.20): the
>   pause menu's "glossary" button now opens a window titled "Glossary", above the menu. The owner: "a column on the left with
>   a list of glossary terms alphabetically, and a larger column on the right, defaults to empty".
>   - A click on a title shows the entry on the right: its title in gold, then its text. A linked word has its term's tooltip,
>     and a click on it opens that entry in the reader.
>   - **For scripts:** a list made with `selectable = true` can keep one chosen row filled (`lib/list.lua`).
> - **The number field, for scripts** (CK-306, 2026-11-14; `owner-direction-settings-designer-r3.md` and `-r5.md`; §3.21):
>   `scripts/ui/lib/numberfield.lua` is a field that a whole number is typed into. A click starts the editing. Enter, Tab or a
>   click elsewhere applies the number, brought into its range. Escape puts the old number back and closes nothing. Since
>   CK-308 the graphics tab's resolution fields are the first shipped ones (below). Since CK-329 Tab applies a field only
>   when it moves on to another one (below).
> - **The graphics settings, for scripts** (CK-307, 2026-11-14; `owner-direction-settings-designer-r3.md` and `-r4.md`; §3.17):
>   the configuration and the settings file take `[ui] list_look` and `[window] width` and `height`, and the settings file
>   takes `[ui] scale`. `settings.resize(width, height)` resizes the game's window, and a change of `[ui] scale` now acts while
>   the game runs. Since CK-308 the graphics tab calls them, and the game opens at the resolution kept (below).
> - **Key capture and live key bindings, for scripts** (CK-309, 2026-11-14; `owner-direction-keys-designer-r1.md` and
>   `-r2.md`; §3.17): `settings.capture_key` gives a script the next key the player presses, `settings.set_bindings` changes
>   the keys of the player's actions while the game runs, and the settings file keeps them in `[input.bindings]`. Escape's
>   action, `close`, is fixed. Since CK-310 the settings window's input tab calls them (below).
> - **Rebinding keys** (CK-310, 2026-11-14; `owner-direction-keys-designer-r1.md` and `-r2.md`,
>   `owner-direction-game-menu-manager-r9.md` and `-r10.md`; §3.18): the settings window's input tab now changes the keys.
>   Each action has two key slots, the look the owner chose: "lets do K1 for now".
>   - **A click on a slot** makes it wait for a key, and the next key pressed is set. Escape cancels the wait. Backspace, or a
>     right-click on the slot, empties it. The owner: "right click should clear, backspace while waiting".
>   - **A key that another action has** opens the prompt "Key in use", with "replace", "clear" and "cancel", and "swap" when
>     the slot had a key of its own. The owner: "it should pop up a popup for confirmation on replacement of the old value".
>   - **The menu's row** (Escape) is greyed and cannot be changed. "defaults" puts every key back.
>   - **For scripts:** `window.set_modal_overlay` gives a modal window a layer of its own, just under it.
> - **The text field, for scripts** (CK-303, 2026-11-14; `owner-direction-save-load-designer-r1.md`; §3.22):
>   `scripts/ui/lib/textfield.lua` is a field that a line of text is typed into, with a caret that Left and Right move. It
>   counts characters, not bytes, and takes only characters the project font draws. It shares its editing with the number
>   field through the new `scripts/ui/lib/fieldedit.lua`, so one field edits at a time, of either kind. Since CK-305 the
>   save/load screen's name field is the one shipped text field.
> - **The scenario's id, for scripts** (CK-320, 2026-11-14; `owner-direction-save-load-designer-r1.md`; §3.6):
>   `game.scenario()` returns the running scenario's id, such as `ireland_768`. The save/load screen makes its generated
>   save name from it.
> - **Two faults of the input tab's second slot fixed** (CK-322, 2026-11-14; §3.18): on an action with no keys, emptying
>   the second slot ended in a Lua error, and a key set there was lost. Emptying an empty slot now changes nothing, and a
>   key set there is the action's first key.
> - **Three faults of the input tab fixed** (CK-323, 2026-11-14; §3.18): "defaults" left no tab marked in the tab column,
>   the wheel scrolled the rows only over the scroll bar, and every change of a key sent the rows back to the top. The tab
>   now stays marked, the wheel scrolls anywhere over the rows, and a change keeps the rows where they were.
> - **Key capture and typing: faults fixed** (CK-321, 2026-11-14; §3.17, §3.19): cancelling a capture no longer ends the
>   hold on a captured key that is still down, so that key's repeats cannot fire an action. A request to turn typing on
>   that arrives while the key is held is no longer lost: it is applied when the key is let go. For scripts,
>   `typing.cancel_capture` cancels a capture and lets a field be edited again at once.
> - **The save/load screen** (CK-305, 2026-11-14; `owner-direction-save-load-designer-r1.md` and `-r2.md`; §3.23): the
>   pause menu's "save / load" button now opens a window titled "Save / Load", above the menu. The owner: "a list of cards
>   with each card representing a save", and "a seperate new save button as well, and a textbar on top that autofills with
>   a generated save name".
>   - **On top** are the name field, which holds a generated name such as `ireland 768, 3 Mar 771`, and "new save".
>   - **Each save is a card** with its name, its in-game date and when it was written. A click chooses a card, and the
>     chosen card shows "load", "save" and "delete". A save that this build cannot load is greyed and can only be deleted.
>   - **The list bar** (§3.14) filters by version and sorts. It opens showing only this version's saves. The owner:
>     "default it to only show the current game version".
>   - **It asks first** before saving over a save and before deleting one. Before a load it asks only when the game has
>     unsaved changes. The owner: "Delete asks", and "load only asks if the current state is not already saved".
>   - **After a load** the screen and the menu close, and the loaded game waits paused.
>   - **For scripts:** `pointer.set_gate` holds back the pointer events of an update, a card's view can put its buttons'
>     hit regions above the card's own (`raise_hits`), and a window made with `keep_open` can refuse Escape.
>
>   That is the last of the four save/load parts: CK-302 and CK-311, CK-303, CK-304 and CK-305.
> - **The graphics tab** (CK-308, 2026-11-14; `owner-direction-settings-designer-r1.md` and `-r3.md` to `-r5.md`; §3.18): the
>   settings window has a fourth tab, "graphics", between general and map. The owner: "it should be 'resolution' with two
>   values available to input, here the player can input whatever numbers they want, and it will clamp to minimums and
>   maximums, and clamp the ui scale too".
>   - **"resolution"** is two number fields, width `x` height, of five digits each. An applied pair is brought into the
>     range, from 1280 by 800 up to the screen, and the window is resized to it. A resize by hand shows in the fields.
>   - **"UI scale up to"** is three buttons, 1, 1.5 and 2. A scale the size shown cannot hold is greyed. When an applied
>     resolution cannot hold the scale chosen, the choice drops to the largest that fits. The owner: "clamps, the 2 becomes
>     a 1.5 right after the user sets the text in the textbox".
>   - **"list look"** is "cards" or "rows": the choice the location panel's two look buttons make, now kept in the settings
>     file. Both places show one choice.
>   - **"defaults"** puts the graphics settings back, and the window goes to the resolution then in force.
>   - **At start** the game opens its window at the resolution kept, no longer at a size written in the script.
> - **The frame-rate limit** (CK-313, 2026-11-14; `owner-direction-settings-designer-r3.md` to `-r5.md` and
>   `owner-direction-game-menu-manager-r8.md`; §3.17, §3.18): `[frame] fps_limit` limits how often a frame is drawn, from 30 to
>   240 frames a second, or `"none"`, the default. The owner: "we also need, graphics options for fps, another unimplemented
>   engine feature", and "30 to 240 is fine".
>   - **The "frame rate" row** of the graphics tab has a number field, `fps` and a "none" button. While "none" is lit the
>     field is greyed and keeps its number, and a click on it turns the limit back on with that number.
>   - **Only drawing is limited,** on native Metal: the script's updates, the input and the game's clock keep their rates.
>   - **For scripts:** a number field can be greyed and still answer a press (`greyed`, `on_enable`; §3.21).
> - **Window modes** (CK-312, 2026-11-14; `owner-direction-settings-designer-r3.md` and `-r4.md`,
>   `owner-direction-game-menu-manager-r8.md` and `-r9.md`; §3.17, §3.18): the graphics tab's "window mode" row chooses
>   "windowed", "windowed fullscreen" or "fullscreen", kept as `[window] mode`. The owner: "then seperately will be the
>   window mode buttons 'windowed', 'windowed fullscreen', and 'fullscreen'".
>   - **Windowed fullscreen** is a window with no title bar that covers the screen, drawn at the screen's own pixels. The
>     resolution fields are greyed there and show that size.
>   - **Fullscreen** covers the screen the same way and draws at the resolution kept, scaled to the screen. A resolution
>     of another shape than the screen keeps its shape between black bars: the owner chose "Keep shape, bars". A press,
>     a scroll or a hover on a bar reaches nothing.
>   - **A change of mode** acts at once and is kept. It never changes the resolution kept.
>   - **No automated test switches a real window's mode:** the mode's geometry is tested as arithmetic, and the switch
>     itself is for the owner to check by hand (`docs/window-design.md` §8).
>   - **For scripts:** a number field can be made inactive (`inactive`, `field:set_inactive`; §3.21).
> - **Window requests reach the game's window** (CK-325, 2026-11-15; `owner-direction-window-modes-dead-manager-r1.md`;
>   §3.17): a fault the owner found in the running game. The owner: "im changing around between fullscree, windowed, and
>   windowed fullscreen in the settings page, and its not doing anything".
>   - **The cause:** the application runs its window loop on a wrapper that makes the real window backend late, and the
>     wrapper did not pass on a change of mode, a resize or text input on and off. The settings were kept and written,
>     and the window got nothing.
>   - **Since CK-325** the wrapper passes on every call. So these now reach the game's window: a window mode chosen on
>     the graphics tab, a mode kept for the start, an applied resolution, and text input turned on for a field.
> - **A key for fullscreen** (CK-326, 2026-11-15; the same record; §3.17, §3.18): F11 switches the window mode. The
>   owner: "ok just use F11, we will deal with the fullscreen shortcut when i implement a menubar".
>   - **In windowed** it goes to fullscreen, and **in fullscreen or windowed fullscreen** back to windowed. The mode is
>     set and kept as a press on the graphics tab's button sets and keeps it.
>   - **It is an action,** `window_fullscreen`. The input tab lists it as "fullscreen" in its game group, after
>     quickload, and it can be rebound there.
>   - **It does nothing** while the pause menu is open, while a field is edited and while a key slot waits for its key.
>   - **For scripts:** `scripts/ui/lib/fullscreen_key.lua` is the key's module, and `menu.opens()`, `typing.changes()`
>     and `typing.capturing()` are new.
> - **The location panel's first tab is the place's name** (CK-328, 2026-11-15;
>   `owner-direction-hand-check-results-manager-r1.md`; §3.13): the window no longer draws the place's name as a title
>   beside a tab that said "location". ck-manager proposed "make the tab show the place name" from the owner's hand
>   check, and the owner: "6) file this".
>   - **The first tab** shows what it showed, and follows the place chosen.
>   - **A name too wide for the bar** is cut to its first 12 characters and "…", and then to its first character. The
>     pops and buildings tabs shorten with it, to "pop" and "bld" and then to "p" and "b".
>   - **The place's tooltip,** which the title had, is on that tab at every length of its label.
>   - **For scripts:** `tabs:set_labels(key, full, short, tiny)` changes a text tab's labels, and a tab item made with
>     `label_tooltip = false` keeps the tooltip its caller attached (`lib/tabs.lua`).
> - **Tab moves between the open fields** (CK-329, 2026-11-15; the same record; §3.18, §3.19, §3.22): while a field is
>   edited, Tab applies it and starts the next field, and Shift+Tab the one before. The owner: "just tab through all
>   open text fields".
>   - **The open fields** are the number and text fields made with the editing field's owner that are neither greyed
>     nor inactive, from the top down and then from the left. The order goes round.
>   - **On the graphics tab** Tab goes from the width to the height to the frame rate, and passes the frame rate over
>     while "none" is lit: it turns no limit on.
>   - **With one open field** Tab and Shift+Tab do nothing, and the field goes on editing. Before CK-329 Tab applied a
>     field and ended its editing.
>   - **Shift+Tab is a typed entry of its own,** `backtab`, from the Cocoa window to the script. Its direction is fixed
>     when the key is pressed.
> - **The save/load screen says whether the game is saved** (CK-330, 2026-11-15; the same record; §3.23): the word
>   "saved" in green, or "unsaved" in grey, is at the top of the screen, above the name field. The owner: "just a
>   green text 'saved' or grey text 'unsaved' should suffice".
>   - **The word is the game's own flag** (`docs/places-time-design.md` §5.3), which `game_time` now carries as
>     `unsaved` (§3.6). It changes while the screen is open.
>   - **Whether a load asks is still the game's to decide,** at the load. The word is not read for it.
>   - **The green** is a new theme colour, `saved`, `#5fb35a`.
> - **The keyboard and a covering window** (CK-331 and CK-332, 2026-11-15; `docs/window-design.md` §8): two faults in
>   the Cocoa window, found by reading the code after the owner reported that the game in fullscreen did not take the
>   keyboard back and stayed frozen once the owner had switched away and come back.
>   - **CK-331:** the window's class now says it can be the key window in every mode. A plain borderless window says
>     no, so once it had given the keyboard up it could not take it back, and the game runs no update while its window
>     is not focused.
>   - **CK-332:** after a change of mode the game's view is the window's first responder again, and a window that was
>     key before the change is made key again.
>   - **The owner saw both work, by hand, on 2026-11-15:** the hand-check items `f11-refocus` and `f11-toggle` are
>     marked pass. No automated test switches a real window's mode or tests focus.
> - **Title-bar tabs follow the panel's side** (CK-339, 2026-11-15; `owner-direction-title-tabs-manager-r1.md`; §3.13):
>   the location panel's three tabs start at the left of its title bar, where a title starts, and the ledger's two stay
>   at the right. The owner, of the place-name tab in the second hand check: "the problem i have is that it is right
>   justified, i want it left justified", and then: "the ledger is on the right of the screen, so it makes sense to
>   right justify, the panels for locations and etc are on the left, so these should be left justified."
>   - **Nothing else of the tabs changed:** their labels, how they shorten, their tooltips and the close button.
>   - **For scripts:** `tabs.new` takes `align`, `"left"` or `"right"`; without it, `"right"` (`lib/tabs.lua`).
> - **A top layer, drawn after the scene** (CK-333, 2026-11-15; §2.3, `docs/scene-design.md` §8.5): the engine can
>   draw a second, small set of quads after every quad of the UI's scene. It is the first part of the debug layer the
>   owner asked for: "i want the debug layer to be text drawn over the entire rendered screen, at the highest level,
>   so that it is always on top" (`owner-direction-designer-r1.md` in `.pipeline/coordination/debug-shell-design/`).
>   - **Since CK-335 the debug line is drawn through it** (below). No Lua call reaches it: it is the application's.
>   - **It takes no pointer input,** and it has limits of its own: 1,024 quads and 16 groups.
> - **Shown-frame times, and drawing at every refresh** (CK-334, 2026-11-15; §3.17, `docs/scene-design.md` §9): two
>   more engine parts, for the debug layer's frame rate. The Metal presenter keeps the times at which the display
>   showed its latest 512 frames, and has a switch that makes it draw a frame at every display refresh, not only when
>   one is wanted.
>   - **Since CK-335 the debug line uses both** (below). With the line off, or showing updates, the switch is off
>     and the game draws on demand as before.
>   - **The frame-rate limit still decides** when a frame may start.
> - **The debug layer's first level** (CK-335, 2026-11-16; §3.24): F3 shows one line at the bottom left of the window,
>   above the whole UI, that reads the frame rate, and F3 again hides it. It is the third part of the debug layer. The
>   owner: "we can have different levels, at the lowest level, just the fps, as i develop more we can add other metrics
>   as well for extra levels of debugging. this would be a tool for me developing, and something players/modders could
>   use" (`owner-direction-designer-r1.md` in `.pipeline/coordination/debug-shell-design/`).
>   - **The application draws it,** not a script: it shows over tooltips and the pause menu, and F3 acts with the
>     menu open and while a field is edited.
>   - **Two settings keep it,** `[debug] level` and `rate`, in the configuration and the settings file (§3.17).
>   - **The key is an action,** `debug_layer`, and it can be rebound.
>   - **It follows the UI scale,** as the UI's own text does (§3.3).
>   - **On native Metal only,** and only in a run that has loaded a font.
> - **A development page, and the key's row** (CK-336, 2026-11-16; §3.18): the settings window has a fifth tab,
>   "development", with the debug layer's level and the rate it shows, and the input tab has a "debug layer" row. It
>   is the fourth part of the debug layer. The owner: "we can keep the setting in the same settings file and have a new
>   entry to the settings page titles "development". we can keep this hidden if we want to later, it should have
>   options for 'debug layer level', just off and level 1 for now."
>   (`owner-direction-designer-r2.md` in `.pipeline/coordination/debug-shell-design/`).
>   - **The page follows the key:** a level changed with F3 while the page shows lights the other choice by the next
>     update.
>   - **The settings window is 17 wider,** because "development" is its longest tab name.
> - **The debug line in a window opened in points** (CK-341, 2026-11-16; §3.24) has the size the design gives, at 2
>   points a UI pixel. Until then it was half that size there. The game's window is opened in pixels and is unchanged.
> - **The debug line read 0 in the game** (CK-343, 2026-11-16; §3.24, `docs/scene-design.md` §9): a fix. In the game
>   the line showed `0 fps`, and the request to draw at every refresh never reached the presenter. The owner's hand
>   check found it. The application's wrapper round the Metal backend passed on neither the shown-frame times nor that
>   request. It passes both on now, and the owner then saw the number: "the fps looks like its working now"
>   (`owner-direction-vsync-manager-r1.md`).
> - **A vsync setting** (CK-344, 2026-11-16; `owner-direction-vsync-manager-r1.md`; §3.17, §3.18): `[frame] vsync`, on
>   by default, says whether a frame's showing waits for the display's refresh. The owner, with the line at 120 and no
>   limit set: "im thinking that vsync is being forced on. this needs to be a setting in the graphics that we can turn
>   off optionally".
>   - **The "vsync" row** of the graphics tab, below "frame rate", has two buttons, "on" and "off".
>   - **On native Metal only,** and a change acts at once. The frame-rate limit still applies with vsync off.
>   - **Not seen yet:** that the rate goes above the display's with vsync off is the owner's check by hand.
> - **Graphics "defaults" counts as an unsaved change** (CK-345, 2026-11-16; §3.6, §3.18) when it changes the list
>   look. Until then a "defaults" that put rows back to cards left the game reading as saved, so a load after it could
>   skip its question. The guide's review found it (GUIDE-1).
> - **The input tab's rows keep fine wheel movement** (CK-346, 2026-11-16; §3.18): small wheel steps add up. Until then
>   the rows' position was kept rounded to the pixel grid, so steps of a point each could move nothing one way and too
>   far the other. The guide's review found it (GUIDE-2).

## Owner answers (2026-11-07)

From `.pipeline/coordination/m8-design/owner-answers-r1.md`. **No question is open.**

1. **The look:** "I'll describe it". The owner describes the look, and a mock-up follows the description. Theming (slice 7) waits for
   both. The description is pending. *(Historical: given and mocked up; see "Delivered" above.)*
2. **Escape:** it closes the top window; with none open, it requests the close as today (§3.5). *(Superseded by CK-297: with
   nothing open, Escape opens the pause menu and the run goes on; see §3.15.)*
3. **UI scale:** one `[ui] points_per_pixel` for the font, borders and icons; the old key is refused, naming the new one (§3.3).
   *(Superseded on 2026-11-10: one UI scale still covers the font, borders and icons, but it follows the window, and
   `points_per_pixel` is retired in favour of `[ui] scale`; see §3.3.)*
4. **First real window:** a place window, opened by clicking a place marker (§3.11).
5. **Window positions:** not saved in M8.
6. **Map input and the UI:** "keeping the map input and the ui seperate is important, i think we should require it". Decoupling is
   required in M8: §3.12 and slice 0.

## 1. Owner direction

- **Firm (owner, 2026-11-07, `m8-design/owner-direction.md`).** Milestone 8 is **"UI windows and panels"**: the general window and panel
  framework first, with no gameplay behind it yet. The economy is milestone 9.
- **Firm (`docs/vision.md`):**
  - The game is UI-heavy: "many windows, panels, menus and UI elements".
  - "UI code is kept truly separate from world rendering" (responsiveness).
  - "As much as possible is moddable."
  - The map style: dark background, flat colours, low colour count.
- **Firm (`AGENTS.md`).** No window, renderer abstraction or similar before its design is discussed with the owner. This document is that
  discussion: it goes to the owner before any slice is filed.
- **Firm (owner, standing).** Proportionate work: no engine debug counters, no fixed sleeps, tests in their owning crates.

## 2. What exists (accepted)

### 2.1 The UI VM

- **One Lua VM**, named by `[lua.ui] entry` (`config/codekarl.toml`; `apps/codekarl/src/config.rs`, module docs).
  - It runs on its own owner thread under the `Standard` profile (`crates/lua/src/runner.rs`, `run`).
  - It gets the whole configuration as `config`.
- **Its surface** (`apps/codekarl/src/lib.rs`, the composition after line 575):

  | Global | What it does | Source |
  |---|---|---|
  | `window` | `open`, `set_clear`, `close`, `on_opened`, `on_close_request` | `window_api.rs` |
  | `frame` | `on_update(fn)` | `frame_api.rs` |
  | `render` | `create_quad`, `set_position`, `set_rect`, `destroy_quad`, legacy `quad`/`clear_quad` | `render_api.rs` |
  | `texture` | `load`, `reload`, `release`, `status` | `texture_api.rs` |
  | `game` | `on_time`, `on_hover`; only with `[game] scenario` | `game_api.rs` |
  | `font` | `layout`; only with a scenario | `font.rs` |
  | `log` | logging | |

- **Calls in flight.**
  - The VM has a call limit of 4 (`vm.rs`, `UI_CALL_LIMIT`).
  - `frame_update` is refused while 3 are outstanding, so a lifecycle call always has a place (`ui_link.rs`, `post`).
- **Publication.** A completion hook publishes the scene after `startup()` and after each posted callback with a result, and only when
  something changed (`render_api.rs`, `RenderEnd::completion_hook`).
- **Module loading.**
  - `Standard` keeps Lua's `package`/`require` with Lua's default search path (relative to the process's working directory). No path is
    set for `scripts/ui/`.
  - So `scripts/ui/main.lua` keeps its line helpers as local functions: "The UI VM has no module loading".
- **The process locale is fixed:** `os.setlocale` is removed in every VM (`runner.rs`, CK-200).

### 2.2 The scene

**Persistent ordered quads** (`crates/render-2d/src/scene.rs`, `bridge.rs`; `docs/scene-design.md` §8):
- **Placement:** a quad is a whole texture placed at a rectangle in window points (`FrameQuad`: texture, x, y, width, height).
- **Painter order** is creation order, kept stable (`scene.rs`: "in stable painter order"). There is no call to reorder, hide or group
  quads.
- **No per-quad colour or tint, and no clip rectangle.** Clipping happens only at the window edge (`FrameQuad::place`).
- **One sampling filter for the whole scene,** `[render] filter`.
- **Capacity:** `[render] max_quads`, default 131,072 (`SceneLimits::DEFAULT`).
- **Hiding:** with no visibility call, the M7 tooltip hides by moving its quads to −1,000,000 (`scripts/ui/main.lua`, `HIDDEN`).

### 2.3 Composition with the map

- **The map is drawn in Rust.** A map pass writes the map target; the window pass then draws the enlarged map, then the legacy quad, then
  the scene. "The UI is drawn last, over the map, at full resolution" (`docs/map-design.md` §9.2).
- **The scene is the UI layer.** Nothing in the UI is part of the map pass.
- **Since CK-333 (2026-11-15) the scene is no longer the last thing drawn.** A top layer, which the application owns
  and no script can reach, is drawn after it, for the owner's debug layer (`docs/scene-design.md` §8.5). Since CK-335
  the debug line is drawn there (§3.24). While that line is off nothing fills it, and the picture is as it was.

### 2.4 Text (CK-197)

- **The font:**
  - `assets/ui/font/font.toml` holds 5×7 glyphs in an 11-row box, with one PNG per glyph in a single colour (`#ece3cb`);
  - `font.layout(text)` returns glyph textures and offsets (`apps/codekarl/src/font.rs`);
  - **since CK-268 there are three fonts,** each with the same characters and a replacement glyph:

    | Name | File in `assets/ui/font/` | Box height | Glyph images |
    |---|---|---|---|
    | `standard` | `font.toml` | 11 rows | `glyphs/` |
    | `small` | `small.toml` | 9 rows | `small/` |
    | `tiny` | `tiny.toml` | 8 rows | `tiny/` |

    - `small.toml` and `tiny.toml` are in `font.toml`'s format with one more key, `height`. The loader refuses, naming the file, a
      missing `height`, one outside 5 to 11 or other than the 9 and 8 it expects, a glyph without exactly that many rows, and a
      missing character; the width (1 to 5) and equal-digit-advance rules are the standard font's. `font.toml` itself has no `height`.
    - `font.layout(text, name)` takes the font's name as an optional second argument and returns that font's `height` and textures.
      With no name it is the standard font, as before. Any other name is a Lua error naming the three.
    - `text.line(x, y, group, colour, font_name)` (`scripts/ui/lib/text.lua`) keeps an optional font name on the line, and `text.set`
      lays out with it; a line without one is in the standard font.
    - `assets/ui/font/make_font.py` writes the images of all three, and its `--check` covers all three folders.
    - The small and tiny glyphs are the owner-approved art, kept as `assets/ui/font/tooltip-fonts-art.txt`; a test checks every
      glyph of both files against it. Their provenance is in `docs/ui-art-provenance.md`;
  - the scale is the UI scale of §3.3 (since CK-256; it was `[ui] points_per_pixel`, which owner Q3 renamed from
    `font_points_per_pixel`, CK-208);
  - besides printable ASCII, the fada vowels and the middle dot, it has superscript digits and signs (⁰–⁹, ⁺, ⁻) and subscript digits
    (₀–₉), 3×5 glyphs drawn high or low in the box (CK-260); every other character draws the replacement glyph.
- **The layout helpers:** `scripts/ui/main.lua`'s `line`/`set`/`move`/`destroy` keep one quad per glyph and touch only what changed.
- **The panel background** is `assets/ui/font/panel.png`, one pixel of `#2a2119`, stretched.

### 2.5 Delivery from the game (CK-197, CK-198)

- **The calls:** `game_time` and `game_hover` are posted by the UI link (`ui_link.rs`), latest wins, only on change, outside the reserved
  call place.
- **Hover is computed in Rust,** by the map controller (`map_app.rs`, `Hover`, `hover_at`), and given to Lua as
  `{id, name, left, right, y}` (`game_api.rs`, `hover_arguments`).
- **The tooltip** places itself against a hard-coded `WINDOW_WIDTH = 800` (`main.lua`), because the UI script does not register
  `frame.on_update`, which carries the window size.

### 2.6 Input (CK-189 and earlier)

- **Keys** become named actions through `[input.bindings]` (`crates/input`; `docs/scene-design.md` §10.1).
  - **Since CK-315** a binding fires only with exactly the modifiers it names, decided at the press of its main key.
  - `close` is reserved: its press requests the window close with source `key`.
  - The time and save actions become simulation controls (`apps/codekarl/src/game/controls.rs`).
  - The six map actions pan and zoom (`map_app.rs`).
  - **Since CK-326** `window_fullscreen` is neither: the game's UI script reads its press and sets the window mode (§3.17).
- **The pointer** is the left button, moves and vertical scroll only (`crates/input/src/lib.rs`, `PointerEvent`). There is no right
  button and no text input.
  - **Since CK-269** `PointerEvent` also has `ButtonDown` and `ButtonUp`, each with a `PointerButton` (`Middle` or `Right`) and its
    position: a press and a release of those buttons. `Down` and `Up` are still the left button, and the one held flag
    (`pointer_held`) is still the left button's: the other buttons have no held state. Other mouse buttons are not reported, and
    there is still no text input. Both window backends report them: Cocoa (`rightMouseDown:`, `otherMouseDown:` for button 2 and
    their releases; a drag with either held still moves the pointer; a right click opens no context menu) and GLFW (buttons 1 and 2).
    §3.5 says where they go.
  - **Since CK-314** there is text input: what the player types reaches the UI as typed entries, a list apart from the key
    actions and the pointer's events (§3.19).
- **One snapshot goes to three consumers** (`ui_link.rs`, `CodekarlUi::post`):
  1. the UI VM gets `frame_update` (asynchronously, on its thread);
  2. once the post is accepted, the **map controller** is updated synchronously on the main thread with the same snapshot;
  3. the **simulation controls** are then sent.
- **The UI never sees the pointer.** `frame_update` carries `dt`, `elapsed`, `sequence`, the window size, `actions`, `transitions`,
  `overflow` and `reset` (`ui_link.rs`, `update_table`), but no pointer fields. The map consumes every press, drag and scroll.
- **A map run keeps `frame_update` on** whether or not the script registers it (`frame_api.rs`: `control.set(registered || map_enabled)`).

### 2.7 What M8 has to add

These are the gaps against "many windows, panels, menus":
1. a click on a panel would also drag the map, and the UI cannot see the click;
2. no z-order or visibility other than creation order and moving off-screen;
3. moving a window means one `set_position` per quad;
4. no clipping for scrolled content;
5. one text colour, and no tint for hover, pressed or disabled states;
6. no way for UI code to share modules;
7. no UI-to-simulation path except key bindings.

## 3. The proposed model

### 3.1 Who owns what (Proposal)

- **Lua owns the UI's state and logic.**
  - What it holds: which windows and panels exist, their contents, their positions, their z-order, focus, and widget state such as
    hovered and pressed.
  - This keeps the UI moddable: it is script and data, with no Rust per widget.
- **Rust owns what must be synchronous or fast,** and stays generic, with no concept of a "window" or "button":
  1. **Drawing:** the scene's quads, grouped and ordered (§3.4).
  2. **Pointer routing:** each pointer event is decided on the main thread against the UI's last published hit regions (§3.5). The map and
     the UI never both act on one event.
  3. **Text layout:** `font.layout` (exists).
- **UI state is never game state.**
  - It is not journalled and never reaches the gameplay VM. The rivers and roads map-layer visibility choices are saved in the save header; other UI choices, including the map mode, are not saved.
  - The UI changes the game only through controls the simulation already accepts (§3.6), so CK-192's reproducibility is unaffected.
- **Separate from world rendering.**
  - The UI runs on its own thread and publishes immutable frames.
  - The map's pass never waits for Lua: the map is **drawn** at the frame rate whatever the UI is doing.
  - **Map input never waits on the UI (Firm, owner Q6; §3.12).**
    - **Today it does.** The loop posts a new update only when no update callback is outstanding (`crates/window/src/main_loop.rs`,
      `post_update`). The map controller and the time controls take the snapshot only after the UI VM accepted the post (`ui_link.rs`,
      `CodekarlUi::post`). So a slow UI callback stalls panning, zooming and time presses.
    - **M8 changes that first,** in slice 0. Input is consumed on the main thread at every input tick; the map and the simulation get
      their share at once; only the UI's share waits for the UI.

### 3.2 Vocabulary (Proposal)

- **Panel:** a rectangle of UI anchored to a window edge or corner, such as the date readout, a top bar or a time-control bar. It cannot be
  moved by the player.
- **Window:** a panel the player can open, close, raise and drag by its title bar. Windows form a stack: the most recently raised is on
  top.
- **Widget:** an element inside a panel or window:
  - M8 needs **label**, **button** (text or icon), **close button**, **separator** and **scroll list** (a vertical list of labels or
    buttons with a scroll position);
  - more widgets come with the systems that need them, in M9 and later.

### 3.3 Layout (Proposal)

- **Units:**
  - **UI units.** Every position and size is a multiple of the UI pixel, which is **2 UI units** (`ui.P`, `scripts/ui/lib/ui.lua`).
    In a window opened in points (tests and demos) a unit is a point; in a window opened in screen pixels (the game, CK-257) a unit is
    `s` screen pixels, where `s` is the UI scale (CK-256).
  - **One UI scale (Firm, owner Q3; follows the window since 2026-11-10, `owner-direction-ui-size-r1.md`):**
    - `s` is 1, 1.5 or 2, so a UI pixel is 2, 3 or 4 screen pixels, for the font, panel art and icons alike. It is the largest whose
      `1280·s × 800·s` screen pixels the window's drawable holds (1 from 1280×800, 1.5 from 1920×1200, 2 from 2560×1600), or a lower
      `[ui] scale` (1, 1.5 or 2) when the config sets one. Scale 2 on a 2× display is the look of the old default.
    - The UI's view is `⌊drawable pixels ÷ s⌋` units; pointer positions, hits and point-scroll amounts are converted to units at the
      same scale; a scale change reaches the UI as a resize. In a pixels window `window.open` returns the first view in units.
    - `[ui] points_per_pixel` is retired and refused, naming `[ui] scale`; `[ui] font_points_per_pixel` keeps its own refusal.
    - **Since CK-335 the debug line follows the scale too** (§3.24). The application draws it, in the same units, and
      no script places it. The owner: "follow the ui scale" (`owner-direction-designer-r6.md` in
      `.pipeline/coordination/debug-shell-design/`).
- **Anchors:** a panel's rectangle is an anchor (one of 9: corners, edge midpoints, centre) plus an offset and a size.
  - When the window size changes, anchored panels are recomputed.
  - Windows keep their position, clamped so the title bar stays reachable.
- **Inside a panel or window:** a vertical or horizontal stack with fixed spacing and padding. Sizes come from content: a label's text
  width, or a button's text plus padding.
  - There is no constraint solver and no flex layout.
  - A scroll list has a fixed height and clips (§3.4).
- **The window size** reaches Lua through `frame_update`'s `width`/`height`, which exist already. The UI script registers
  `frame.on_update` and relayouts only when the size changed. This also fixes the tooltip's hard-coded 800 (§2.5).

### 3.4 Drawing: scene groups (Proposal, engine)

The one engine change for windows: **ordered groups of quads**, added to `ck-render-2d`'s scene and the `render` API.

- **Order:**
  - `render.create_group{}` returns a group token.
  - A quad is created in a group (`render.create_quad{group = g, ...}`). With no `group`, it goes in the **base group**, which is always
    the bottom one, so existing scripts behave as today.
  - Groups are drawn in group order, and quads within a group in creation order. Painter order stays total and deterministic.
- **The calls:**
  - `render.raise_group(g)` puts the group on top, and `render.lower_group(g)` puts it at the bottom, above the base group.
  - `render.set_group_visible(g, bool)` shows or hides every quad of the group. A hidden group is skipped when the frame is built.
  - `render.set_group_offset(g, x, y)` translates every quad of the group by whole points. Dragging a window is one call, not one per
    quad.
  - `render.set_group_clip(g, rect | nil)`: the group's quads are clipped to that rectangle.
    - **The rectangle is in absolute window points** and is not moved by the group's offset, so scrolling (changing the offset) keeps the
      clip still.
    - The renderer trims the destination and source rectangles exactly as `FrameQuad::place` already does at the window edge. No scissor
      state is needed, and both backends keep their batching.
  - `render.raise_groups{g1, g2, ...}` puts the listed groups on top, in that order, as one change.
  - `render.destroy_group(g)` destroys the group and all its quads.
- **Groups are flat** (r2, ck-reviewer-1's question 3): no nesting, one offset and one clip per group.
  - **A window is two groups** that the library keeps adjacent:
    - its **chrome** (body, border, title bar, close button), unclipped;
    - its **content** above it, clipped to the content rectangle, whose offset is the window position plus the scroll.
  - **Coherence comes from publication,** not from the engine knowing the pair. A scene frame is published once per callback, after it
    completes (`RenderEnd::completion_hook`), so every change made in one callback appears together:
    - **raise** is `raise_groups{chrome, content}`;
    - **drag** sets both offsets and the content clip;
    - **hide** sets both groups' visibility.

    No frame can show a raised chrome with unraised content, or a moved window with an unmoved clip.
  - Nesting is not needed in M8 (windows do not contain windows). It is out of scope.
- **Tint:** `create_quad{..., tint = {r, g, b, a}}` and `render.set_tint(quad, tint)`, a premultiplied multiply.
  - With it, one white glyph set draws text in any palette colour, and a button can show hover, pressed and disabled states.
  - The default is white, which is today's look.
  - Tint is a per-instance value in both backends' scene shaders.
- **Cost:**
  - Groups add an order index and an offset to each published frame.
  - A frame is still built in O(live quads) outside the publication lock, under `scene-design` §8.1's rules.
  - The renderer resolves group visibility, offset and clip while building the frame. The GPU sees ordinary quads.
- **Limits:**
  - `[render] max_groups` (default 4,096, range 1 to 65,536) caps the groups.
  - `max_quads` still caps the quads.
  - A refusal is a catchable Lua error, as for quads.
  - Since CK-333 the top layer has limits of its own, 1,024 quads and 16 groups, apart from the scene's
    (`docs/scene-design.md` §8.5).
- **Scene calls after the window loop has ended** (CK-285, 2026-11-13, from the owner's report: closing the window with a
  tooltip open logged `run failed: ui callback frame_update failed: … render.raise_groups: the resource service has ended`).
  - **A UI callback can still be running or queued when the loop ends.** The loop keeps posting updates while a close request is
    outstanding, and a quit ends it at once. After the loop returns, the run waits up to 1 s for the calls still outstanding (the
    late-callback drain, `apps/codekarl/src/windowed.rs`), and only then closes the resource service.
  - **The scene bridge is detached as the loop ends,** before that wait. A scene edit made afterwards is accepted by the writer and
    its publication is discarded and counted (`crates/render-2d/src/bridge.rs`).
  - **One end for every scene call** (`apps/codekarl/src/render_api.rs`). The group calls and `render.set_hit` refuse with "the
    resource service has ended" at the same moment as the quad calls: when the resource service is closed, or when the scene
    writer has been ended. A detached bridge alone is not that end.
    - Before CK-285 the group calls and `set_hit` refused as soon as the bridge was detached, although the service was still
      open. A late update that raised a group, set a hit region or moved a window then failed, and the drain reported it as the
      run's failure.
    - A run without a resource service (only tests build one) has no end from the service.
  - **A limitation that remains, disclosed and not changed:** a callback still running or queued when the service itself closes.
    - That can happen after a quit, which skips the drain, or when a callback outlasts the drain. Nothing guarantees an
      outstanding callback has finished by then.
    - Its scene and texture calls then raise the same error, and its failure is reported once, as the late-callback rules
      require (`apps/codekarl/src/windowed.rs`, module documentation). The run was already ending and no state is lost.
    - Changing it means either not delivering queued calls after the end, or not counting that refusal as a failure. Neither
      is scheduled.
  - **Tests:** `group_and_hit_calls_share_the_scene_lifetime_across_detach_service_close_and_end` (`scene_api_tests.rs`) checks
    the nine calls in the three states. The owner's case is in the real chain (`ui_link/group_tests.rs`,
    `the_real_map_population_tooltip_locks_and_opens_its_nested_tooltip`: a locked tooltip, the bridge detached, one more
    update) and in the run closure with fakes (`windowed/tests.rs`,
    `a_scene_write_from_an_update_queued_behind_close_runs_after_detach_but_late_errors_still_fail`).

### 3.5 Input routing between the UI and the map (Proposal)

The main thread must decide **synchronously** who gets each pointer event. It cannot wait for Lua.

- **Hit regions.**
  - A group may carry hit rectangles: `render.set_group_hit(g, {rect, ...} | nil)`.
    - **A finite cap (r4):** at most **16 rectangles per group**, and at most **4,096 live hit rectangles across the scene**. These are
      fixed limits in `ck-render-2d`, like the scene's other limits. A call that would exceed either is refused with a catchable Lua
      error and changes nothing.
    - **Routing cost per event** is therefore at most 4,096 rectangle tests on the main thread, and a snapshot carries at most 64
      pointer events. The rectangles are published as a flat array in painter order (topmost last) with each frame. Hit testing reads it
      without a lock beyond the existing publication exchange.
    - They are in points before the group's offset, and are moved by it.
    - They are **intersected with the group's clip**, so a list item scrolled out of view is not hit.
  - The rectangles are published in the same frame as the quads, so what is hit is what is drawn.
  - A hidden group has no hit region.
- **Routing happens at the input tick** (§3.12), in the link's `input` step on the main thread, before the map controller's update.
  - Each event is routed against the frame the UI most recently published by that tick.
  - The capture state lives in the link, on the main thread.
  - Whether the UI can take a call at that moment does not matter.
  - **Down:** a `Down` inside a visible hit region goes to the UI.
    - The topmost group with a region there is the **owner group**, and the pointer is **captured by that group** until the matching
      `Up`.
    - Otherwise the gesture belongs to the map, as today (drag to pan). Since CK-270 the UI is also told of that press, as a
      `map_down` event (below).
  - **Move and Up** go to whoever holds the capture. With no capture, the pointer position goes to both: the UI gets it to show hover, and
    the map gets it only when it is outside every hit region.
  - **Scroll** goes to the topmost hit region under the cursor if there is one, otherwise to the map (zoom). A scroll during a capture goes
    to the captured group.
  - **Map hover:** the map's hover (`game_hover`) is suppressed while the cursor is over a hit region or while the UI holds a capture, so
    no tooltip is drawn under a panel.
  - **Since CK-312, in fullscreen the picture bounds the pointer.** The input tick carries the window's mode (`InputTick`'s
    `mode`, `crates/window/src/link.rs`). In fullscreen the link routes with the picture's size, in points, as a viewport
    (`ui_link.rs`, `route_pointer_with`): a position outside it, on a black bar, hits no region, and its event is never
    `inside`. The map starts no drag there and takes no scroll, hover or selection from it (`map_app.rs`,
    `map_pointer_in_view`). In the other two modes nothing is bounded this way (`docs/window-design.md` §8).
- **Cancellation** (r2, ck-reviewer-1's question 2). A capture ends with a **`cancel`** event to the UI, never with a synthesized `up` or
  click, when:
  - the snapshot's `reset` is set (focus loss);
  - the published frame no longer gives the owner group a hit region, because it was hidden, destroyed or its regions removed;
  - **pointer detail overflowed** (`pointer_overflow`; `ck-input` keeps at most `POINTER_CAPACITY` = 64 events,
    `crates/input/src/lib.rs`) and the button is no longer held (`pointer_held` is false). The `Up` may have been lost;
  - **the pause menu's key block turns on** (CK-297, §3.15): the first tick that sees the block on ends the gesture someone
    holds, as a focus loss does. A UI capture gets `cancel`, and a map drag ends.

  After a cancel, the rest of that gesture, up to the next retained `Down`, goes to nobody: not to the map, so a cancelled UI drag never
  turns into a pan.
- **Overflow while the button is still held** keeps the capture. The UI gets the current position as one `move`. This mirrors the map
  controller's own overflow rule, which re-syncs a drag from `pointer_position` and ends it when `pointer_held` is false
  (`map_app.rs`, the `pointer_overflow` branch).
- **A lost `Down`** (overflow with no capture) starts nothing. As with the map, a gesture begins only at a retained `Down`.
- **The UI's input** is a new `pointer` field in `frame_update`:
  `{x, y, held, overflow, events = {...}, over = group_token | false}`.
  - `events` lists the UI's routed events in order: `down`, `move`, `up`, `scroll` and `cancel`. Each event has its position in points
    and the **`group`** it was routed to: the owner group for a captured gesture, the hit group otherwise.
  - **`button_down` and `button_up`** (CK-269) are in the same list, in order: a press or release of the middle or right button,
    with `button = "middle"` or `"right"`, its position, the hit key under it (`false` over none, such as the map) and `inside`. A `button_down` or `button_up` also carries `tag`, the tag (`render.set_hit_tag`) of the region it was hit-tested against, when that region has one (CK-381, §3.28).
    - They always go to the UI and never to the map, wherever the pointer is.
    - They are apart from the left button's gesture: they start, end and cancel no capture and no map drag, and `held` stays the
      left button's. There is no held flag and no `cancel` for them, so a consumer must accept a press with no release (focus lost,
      or the release dropped by an overflow) and a release with no press.
    - They have no effect of their own on hover: the event's position is an ordinary latest position, so the UI's `over` and the map's
      hover come out as they would for a move to the same spot.
    - The dispatcher (`lib/pointer.lua`) gives a keyed one to that key's widget like any event, and every widget ignores a kind it
      does not know, so a middle or right click presses, selects and raises nothing.
  - **`map_down`** (CK-270) is in the same list, in order: a left press over no hit region, the press that gives the gesture to the
    map. It is `{kind = "map_down", x, y, key = false, inside = false}`, at the press's position in UI units.
    - Nothing else changed: the map still gets the press and owns the gesture, and its moves and release go only to the map. A press
      over a hit region makes no `map_down`: the UI gets that one as a keyed `down`.
    - It has no key, so the dispatcher gives it to no widget. The tooltips read it: a press on the map closes them (§3.13).
    - The stash keeps it like any event that is not a move. One dropped by an overflow is never delivered.
  - **`functional`** (CK-270): the dispatcher sets `event.functional` on each keyed `down` before any widget hears it: whether that
    key's widget would act on the press (`pointer.functional`, §3.13).
  - **The gate** (CK-305): `pointer.set_gate(fn)` lets a script hold back keyed events before they reach their widgets
    (§3.23).
  - `over` names the topmost group under the cursor.
  - `overflow` repeats `pointer_overflow`, so the library can drop its own pressed state.
  - **Delivery** (r8; replaces r4's, which acknowledged at the accepted post):
    - **Routed exactly once.** Every pointer event still in `ck-input`'s ring at an input tick is routed exactly once, at that tick. The
      mapper is acknowledged immediately after the tick's `input` step (§3.12), so no event is offered twice.
    - **The map's share is applied at the tick.**
    - **The UI's share goes into the link's stash** (§3.12) and is delivered exactly once, in order, by the next accepted
      `frame_update`, unless it is dropped by the stash's own cap.
    - **Two places can drop the oldest detail,** each signalled, never silent:
      - `ck-input`'s ring (`POINTER_CAPACITY` 64, within one tick period), as `pointer_overflow`;
      - the UI stash (64 pointer events, while the UI is busy).

      Either sets `overflow = true` in the UI's next `frame_update`. Dropped events are never delivered to anyone.
    - **The overflow semantics are the cancellation and overflow rules above,** evaluated at the tick:
      - a capture whose button is up is cancelled;
      - a capture still held continues from the current position;
      - a lost `Down` starts nothing.

      On a stash overflow the routing has already been decided correctly at each tick; only the UI's view lost events. The library
      therefore drops its pressed and click eligibility and resyncs from `held`.
  - **What routing sees** (r3; replaces r2's "Latency" bullet, whose claim that the player never clicks something not yet drawn is
    withdrawn).
    - **The policy is the latest published UI state.**
      - Routing uses the hit regions of the scene frame most recently published by the UI's completion hook, read on the main thread
        at the input tick.
      - It does **not** use a presented or adopted generation. No display acknowledgement reaches `CodekarlUi`. The presenters'
        `drawn_generation()` (`crates/gpu-metal/src/presenter.rs`, `crates/render-2d/src/metal.rs`, `clear_only.rs`) is the last
        committed frame, not a displayed-frame acknowledgement, and M8 does not wire it in.
    - **Disclosed lead over the screen.** The published state can be ahead of the displayed one.
      - The renderer consumes the latest snapshot later, on its own thread. A frame being built may still draw the previous one: Metal's
        `SceneSink` builds outside the exchange, and its `before_exchange` test seam marks that interval.
      - **The lead has no wall-clock bound.** The scene's fixed snapshot storage (one latest publication, one consumer and one build
        snapshot, `docs/scene-design.md` §8.1) bounds **memory**, not time. The displayed frame can trail the published state for as long
        as display does not advance: a GPU or display stall, occlusion, minimising, or a slow presenter. Routing keeps following the
        published state throughout.
      - **The player-visible consequence:** a click can follow a UI state (a just-opened or just-closed panel) that the screen does not
        show yet.
      - **Accepted, and stated as a property of the design, not engineered away.** Routing against the displayed generation would need a
        per-frame display acknowledgement from both presenters to the main thread. M8 adds none.
    - **While the UI is busy** (an update outstanding, or the call places full), routing still happens at every tick against the UI's
      last published frame, which cannot change until the UI runs again. A `Down` is routed once, at its tick, and its owner group is
      then fixed by capture.
      - The UI receives its share later, from the stash.
      - The map never waits.
    - **Overflow and reset** follow the cancellation rules above, evaluated at the tick.
    - **Hidden or clipped targets** are judged by the published frame at the tick:
      - a group hidden by then has no region;
      - a region scrolled outside its clip by then is not hit;
      - a `Down` over such a spot goes to the next region down, or to the map if there is none;
      - for an existing capture, a hidden or removed owner region is a `cancel` (above).
- **Typed text** (CK-314) is three more fields of `frame_update`: `typed`, `typed_lost` and `typed_epoch`. The entries wait in
  the same stash as the pointer's events, and the library handles an update's typing before its pointer events (§3.19).
- **A key capture's result** (CK-309) is one more field, `capture`, in the update that carries one (§3.17).
- **Keys** stay global, as now: actions from `[input.bindings]`.
  - A focused window does not take keys from the map or the time controls in M8. Text entry would need that, and it is out of scope.
    - **Since CK-297 the pause menu is the one exception:** while it is open, the game's sixteen key actions reach neither the
      map nor the simulation. Every other action, `close` included, still arrives (§3.15).
    - **Since CK-314 typed text has a route of its own** (§3.19). It takes no key from anyone: a key typed into a widget is
      still recorded as a key, and its action still fires.
    - **Since CK-326 one action is the UI script's own:** `window_fullscreen`, F11 by default. It is not one of the
      sixteen, so the pause menu's block lets it through. The script that acts on it holds it back itself while the menu
      is open, while a widget is edited and while a key capture waits (§3.17).
    - **Since CK-335 one action is the application's own:** `debug_layer`, F3 by default. The application reads its
      press at the input tick, before the pause menu's block, and asks no script. So it acts with the menu open and
      while a widget is edited (§3.24).
  - The one change is **Escape**, the `close` action (Firm, owner Q2): with a window open it closes the top window; with none open it
    requests the app's close as today.
    - **This needs no engine change.** The `close` press already reaches Lua as `close_request` with source `"key"`, and a callback
      that does not return `true` declines (`ui_link.rs`, module docs: a `Returned` that is not `true` is `Answer::Decline`).
    - The library's handler closes the top window and declines when a window is open, and accepts otherwise.
    - The close button (source `"button"`) still always quits.
    - **Since CK-270 an open tooltip comes first:** the handler closes the newest tooltip and declines, so one press closes one
      tooltip, and only with none open does it go on to the top window (§3.13).
    - **Since CK-295 an open list-bar picker comes next:** with no tooltip to close, the handler closes the open picker
      (`listbar.close_open()`) and declines. So the order was: a tooltip, the picker, the top window, the app's close (§3.14).
    - **Since CK-297 the last step is the pause menu, not the app's close.** `main.lua`'s handler is now `menu.close_request`
      (`lib/menu.lua`). For Escape it calls `window.close_request`, and when that has nothing left to close it opens the pause
      menu and declines. So the order is: a tooltip, the picker, the top window, the pause menu, and Escape never ends the run.
      The close button still always quits (§3.15).
    - **Since CK-301, while the pause menu is open,** "the top window" is the top one of the windows above the menu's
      backdrop: the settings window, the glossary reader or, since CK-305, the save/load screen when one is open, else
      the menu. Escape never closes a window under the backdrop (§3.18, §3.20, §3.23).
    - **Since CK-306 a number field that is being edited comes first of all:** the handler puts its old number back, ends
      its editing and declines. So the order is: an editing number field, a tooltip, the picker, the top window, the pause
      menu (§3.21). **Since CK-303** an editing text field is the same step: the one field that edits, of either kind, gets
      its old value back (§3.22).
    - **Since CK-309 a key capture comes before the handler:** while a capture waits for a key, a press of Escape is the
      key it captures, and no close request is made (§3.17). **Since CK-310** that is how Escape cancels a key slot that
      waits in the settings window's input tab. The "Key in use" prompt, while it is open, is the top window that Escape
      closes (§3.18).
    - **Since CK-305 the top window can refuse Escape** (`keep_open`, §3.18). The save/load screen does while a load it
      sent is unanswered: the press then closes no window and opens no menu. An open question of that screen is the top
      window, and Escape closes it as "cancel" (§3.23).

### 3.6 From the UI to the game (Proposal)

- **`game.control(name)`** sends the same `Control` a key binding sends: `"time_pause"`, `"time_speed_1"` to `"time_speed_5"`,
  `"time_faster"`, `"time_slower"`, `"game_quicksave"`, `"game_quickload"` (`controls.rs`, `control_of`).
  - It returns nothing, and an unknown name is an error.
  - **It never blocks.** It is a send on the existing channel (`controls.rs`, `SimControls::send` ignores the send's result). After the
    simulation owner has ended, the control is dropped silently, exactly as a key press is then.
  - It goes through the same channel, so a click and a key are indistinguishable to the simulation and nothing new is journalled.
- **`game.pause()`** (CK-297) sends a control that only pauses, on the same channel (`Control::Pause`; `core.rs`, `pause_only`).
  - A running game pauses with the reason `player`. A paused game is left as it is, its reason (`player`, `error` or `load`)
    included. It never resumes.
  - It takes no argument and returns nothing. An argument is an error.
  - **No key reaches it.** No input action maps to this control, and `game.control` has no name for it: only this call sends it.
  - **Why it is not `game.control("time_pause")`:** that one toggles. A script that toggled on the `paused` it last heard from
    `game_time` would resume the game when that value was out of date. `game.pause()` gives the same result either way.
- **`game.set_modal(on)`** (CK-297) turns the block on the game's own key actions on (`true`) or off (`false`). It takes exactly
  one boolean, returns nothing, and is off at the start of a run. The pause menu is its one caller (§3.15, which lists the
  actions and says what the block does).
- **`game.scenario()`** (CK-320) returns the running scenario's id as a string, exactly as the scenario file gives it:
  `ireland_768`, not a name to show. It takes no argument, and one is an error.
  - It is there whenever the `game` table is, in a run with a scenario, and only in the UI VM: the gameplay VM does not
    get it.
  - It is the same for the whole run, a load included: a save of another scenario does not load.
  - It reads and changes nothing of the simulation. The save/load screen's generated name is its one caller (§3.23).
- **`game.mark_unsaved()`** (CK-311) tells the game that the player made a choice that counts as an unsaved change
  (`docs/places-time-design.md` §5.3). It takes no argument, returns nothing and never waits: it is a send on the same channel.
  - **Its two callers:** a change of the cards-or-rows look (choosing the look that shows makes no call), and the map-mode
    buttons, when the mode shown changes (a mode the map refuses makes no call).
    - **Since CK-308 the look's call is in `lib/list_look.lua`,** which the location panel's look buttons and the graphics
      tab's "list look" row both set (§3.18). So a look chosen in the settings window counts as an unsaved change too.
    - **Since CK-345 "defaults" on the graphics tab makes the call too,** from `lib/settings_window.lua`, when it
      changes the look (§3.18). Until then it made none.
  - Nothing else in the shipped UI calls it. The owner: "simply navigating the ui and windows will not trigger it".
- **The named saves** (CK-302; `docs/places-time-design.md` §5.3): five calls, each run by the simulation owner between ticks.
  **Each waits for the finished operation** and returns a table: `{ok = true}`, or `{ok = false, reason = "..."}` for a
  refusal.
  - `game.saves()` returns `{ok = true, entries = {...}}`: the saves in file-name order, each `{filename, name, fit, this_build}`
    with `written` and `date` when the save's header has them. `fit` is `"fits"`, `"version"`, `"content"` or `"unreadable"`,
    and `this_build` is `"yes"`, `"no"` or `"unknown"`.
  - `game.save(name)` saves the game as a new save under `name`. It never replaces a file.
  - `game.save_over(filename)` saves over a listed save and keeps its name. `game.load_save(filename)` loads one and leaves
    the game paused with `load`. Both refuse an entry that does not fit.
  - `game.delete_save(filename)` removes a listed save, fitting or not.
  - A wrong argument is a Lua error. A refusal is not: it is the table returned, and the game and its files are as they were.
  - After the simulation owner has ended, the answer is a refusal that says the game is no longer running.
  - **Since CK-305 the save/load screen calls all five** (§3.23). Before it no shipped script did.
- **`game.load_save_guarded(filename)`** (CK-311) asks for a load that the game refuses while it has unsaved changes. It
  returns nothing and never waits.
  - **The answer comes later,** to the callback that `game.on_save_result(fn | nil)` registers: `fn(filename, result)`, with
    `result` a table as above. A game with unsaved changes answers `{ok = false, reason = "unsaved"}`: nothing was loaded and
    no file was looked at. Answers are kept, in order, until a callback is registered.
  - **The game decides, not the script.** This request, `game.mark_unsaved()`
    and the save calls reach the simulation owner on one channel, in the order the script made them, so a mark made just
    before the request counts.
    - **Until CK-330 `game_time` had no field for unsaved changes.** It now has `unsaved`, a boolean: the game's flag as
      it was in the snapshot the table was made from (`game_api.rs`). The table's eight fields are `year`, `month`,
      `day`, `hour`, `speed`, `paused`, `unsaved` and `economy_revision`.
    - **A change of the flag alone is a change of the snapshot,** so a `game_time` is posted for it: after a
      `game.mark_unsaved()`, also while the game is paused, and after a save that succeeds.
    - **The field is for showing:** the save/load screen's word reads it (§3.23). It is what the UI was last told and
      can be one delivery behind the game, so a load is still decided by the guarded load's answer.
  - `game.load_save(filename)` is the load for a player who was asked and said yes: it never asks.
  - **Since CK-305 the save/load screen is its caller** (§3.23): every press of a card's "load" sends it, and only the
    question's "load" sends `game.load_save`.
- **`window.set_text_input(on)`** (CK-314) is not a game call. It asks the window's main thread to turn typed text on or off,
  through the window's request slot, and never waits (§3.19).
- **The `settings` calls** (CK-298, CK-307, CK-309) are not game calls either. They are in §3.17: the settings in force,
  the window's resize, the player's key bindings and key capture.
- **No other command path in M8.** Game commands from windows, such as building or trade, come with the systems in M9.

### 3.7 The look in the map's style (Proposal; the look itself pending the owner's description)

**Window colours by kind (CK-427).** `[kind_colours]` in `assets/ui/theme.toml` holds the opaque `#rrggbb` bases
`general` (`#6e130f`), `location` (`#4fb3c8`), `social` (`#6e130f`) and `expedition` (`#c9932e`). General covers ordinary
windows, the ledger, the time and places bars, and tooltip frames; location covers place windows; social covers the character
screen and its life log. Expedition is reserved for its future panel. A player's settings override these bases. A window's
outline is its base; its hot colour keeps hue and saturation and uses lightness `min(0.92, 1.4 × L + 0.03)` in HSL. Title
and pressed text choose the better contrast of palette text and body against the base and hot respectively. Highlighted numbers
use the opposite hue of the palette number colour at the better of lightness 0.75 and 0.30 across both fills; over-limit numbers
choose the better worst contrast of `over_limit` and `over_limit_dark`. Contrast is WCAG 2 on rounded colours. A highlighted
row uses the appropriate title or pressed ink for ordinary text; opaque identity colours stay only at 3:1 contrast. The tooltip's
gold title, time bar speed box and the location and expedition dividers remain data. Managed kinds refuse derived keys in the
file; custom kinds still provide their own outline and hot. Run `tools/colour-sheet OUTPUT.png REPORT.txt` for the owner to
inspect the derived colours and all state/ink/fill combinations under 3:1.

- **Owner Q1:** "I'll describe it". The owner describes the look, a mock-up page follows that description, and the owner approves it
  before slice 7. The bullets below are only the mechanism (nine-slice, palette and theme data), which holds whatever the look is.

- **The panels:**
  - a flat dark body (today's `#2a2119`, or the map's background);
  - a one-UI-pixel border in one light palette colour;
  - window title bars in a second flat colour, optionally with the map's two-tone dither.

  They are drawn from small PNGs: a 3×3 nine-slice of corners, edges and fill, stretched by quads.
- **Text** uses the pixel font, tinted from a small named palette (text, dim, highlight, warning).
- **Data:**
  - colours and nine-slice art live in `assets/ui/theme.toml` and `assets/ui/theme/*.png`;
  - the Lua widget library reads the theme;
  - a mod changes the look by changing data.
- **Before the theming slice,** the mock-up of the owner's description is approved by the owner, as the M7 previews were.
- **Term and number colours in the panels** (CK-280; spec sha256 `3940599b…`; the owner's records are
  `owner-direction-colours-manager-r1.md` to `-designer-r7.md` in `.pipeline/coordination/ui-polish-design/`). The tooltip's two
  colours (§3.13) now hold in the panels too. The owner: "i still want consistent colors for glossary terms and numbers in the game
  menus, not jsut the tooltips" and "all numbers should be green, that's the numerical color, not just the tooltip ones".
  - **Number runs are shared:** `text.number_runs(s)` (`scripts/ui/lib/text.lua`) splits a string into pieces `{text, number}`.
    - A number starts at a digit, takes further digits, a `.` or `,` with a digit after it, and one following `%`.
    - Nothing else is a number: not a sign, `²`, `·` or `—`. `+3` gives only `3`, and `1,200` is one run.
    - `lib/tooltip.lua` uses it too, in place of its own copy, so tooltips draw as before.
    - `text.colour_numbers` and `text.colour_segments` turn a string, or pieces with their own colours and terms, into tinted
      pieces, and `text.set_segments(line, pieces)` draws a line whose pieces each have a tint.
  - **The rule:**
    - **a number** is drawn in a number colour, whatever colour the rest of its text has;
    - **a term,** a word whose tooltip is a glossary explanation, is drawn in `[colour] term` (`#92ddea`);
    - **everything else** keeps its colour: units (`d`, `days`, `L`, `m²`), punctuation, signs, `·` and other words.

    Only colours changed: layout, positions, hit areas and tooltip sources are as they were.
  - **The number colours, and no others** (CK-283 added two for a number past a limit, below). A numerical value is drawn in
    exactly one of:
    - `[colour] number` (`#5fb35a`), normally;
    - its kind's `highlight_number`, when it is drawn on that kind's highlight fill: its `outline` or `hot` colour behind text,
      which includes a list's hovered and pressed rows.

    | Kind | `highlight_number` | Its highlight fills |
    |---|---|---|
    | `place` | `#663069`, dark purple | cyan, with dark text on them |
    | `window`, `time_bar`, `places_bar` | `#d4a8d7`, light purple of the same hue | red, with light text on them |

    `theme.kind(name).highlight_number` gives it. Since CK-427 managed kinds, including `tooltip`, derive this colour from their base; custom kinds without one fall back to `number`.
  - **No good or bad colour** (the owner: "i didnt realize there was a good/bad color, make sure that is not a thing"): no value is
    coloured by being high, low, positive or negative. The theme's `good` colour is removed. A pop's mood has its digits in
    `number` and its sign in `text`.
  - **Where it applies** (the owner chose **"All panels shown"**):
    - **the time bar's date:** the digits are `number`; the month, `·` and `:` stay `text`;
    - **the ledger:** the headings `name`, `people` and `food` are terms; people, food days and a pop's size are numbers. A place's
      name stays `text` (it opens the location tooltip), and a pop's type and culture keep the pop type's colour;
    - **the location tab:** each line's word is a term and its numbers are numbers, on every row of a wrapped line; the price rows
      and plain lines have their numbers coloured too;
    - **pop cards:** the type, culture, religion and the labels `food`, `job`, `needs`, `mood`, `housing` and `crowd` are terms.
      The size, the trend's numbers, the food days, the mood, the housing and the crowd are numbers;
    - **building cards:** the kind, `wage`, each method's name and the `housing` label are terms. Named production methods have hover explanations only. The glossary reader lists the general Method entry. The wage, the method levels, the
      housing count, the staff count and the herd counts are numbers. `staff` and `store` stayed `dim` in CK-280: they opened
      classes, not explanations, and the owner said to leave them for now. Since CK-284 the card says `positions` and
      `storage`, which open explanations and are terms (§3.13);
    - **rows:** a closed row's header and an open row's detail lines follow the same rule. An **open row's header** keeps its cyan
      band and dark words, and its numbers are the `place` kind's `highlight_number`.
  - **Lists** (`lib/list.lua`): `list.new{…, numbers = true}` draws the number runs of each cell and string item in `number` and
    the rest in the cell's colour. On the hovered and the pressed row the numbers use the list's kind's `highlight_number`; when
    the highlight moves, only the rows it leaves and reaches are retinted. Without the option a list draws as before. The ledger
    and the location tab's list set it.
  - **No gold in panels** (the owner's choice): window titles, buttons, tabs, the Help window, the speed boxes and the bars keep
    their colours. Title bars and pressed or selected buttons draw no numbers today; one drawn there later takes its kind's
    `highlight_number`.
- **Numbers past a limit are red** (CK-283; spec sha256 `4c3d9c00…`; `owner-direction-ui-tweaks-manager-r1.md` and
  `-designer-r2.md`). The owner: "this red color is for numbers that are currently hitting or surpassing limits", then, on the
  mock-up: "over 100 should be red, at 100 stays green, that goes for any value, things at their limit should stay green, red is
  for things that are past their limit". This adds a third and fourth number colour to the two above.
  - **The colours:** `[colour] over_limit = "#f66155"`, and `[kind.place] highlight_over_limit = "#4b0b06"` for a number on the
    place kind's light fills, where text is inverted. `theme.kind(name).highlight_over_limit` gives it and falls back to
    `over_limit` for a kind without one. No other kind sets one: no limited number is drawn on a red fill today.
  - **Past, not at.** A number takes the over-limit colour exactly when:

    | Number | Past its limit when |
    |---|---|
    | crowding | it is over 100% (`crowding_pm > 1000`) |
    | housing occupants | occupants > capacity, judged separately for basic and makeshift |
    | storage, and a building's store | used > capacity |
    | building land | in use > the smaller of prepared and buildable |
    | lost to overflow | units lost > 0: a loss means the store was full and more arrived |

    A number exactly at its limit stays green: `100%`, `300/300`.
  - **Only the number past the limit changes.** In `a/b`, `a / b` and `a of b` that is `a`; the capacity `b` stays `number`.
    Units and words are as above.
  - **Where it applies:**
    - **the location tab:** the crowding percentage, each housing occupant count, the storage used, the building land in use and
      the overflow units;
    - **a pop card's** crowd percentage and **an open pop row's** crowding;
    - **an open building row's** store used;
    - **tooltips** (the owner chose **"Yes, tooltips too"**): the classes `crowding`, `pop_crowding`, `housing`, `storage`, `store`,
      `building_land` (its `in use` line) and `overflow`.
  - **Not limits:** staff and herd counts, so a full `16/16` or `64/64` stays green. The ledger's numbers and an open row
    header's numbers have no limit.
  - **How:** a tooltip span may carry `over_limit = true`, and its number runs are then drawn in `over_limit` (any other type is
    an error). A list cell may carry `over_limit` too: its number runs are drawn in `over_limit`, or in its kind's
    `highlight_over_limit` while its row is hovered or pressed. `text.colour_segments` uses a segment's own `number_colour` when
    it has one.

### 3.8 Moddability (Proposal)

- **UI modules:**
  - the UI VM gets a `require` that searches only beneath the entry script's directory (`scripts/ui/?.lua`, `scripts/ui/?/init.lua`);
  - it uses text chunks only, with no C modules and no default `package.path`.
- **The widget library** is ordinary Lua in `scripts/ui/lib/`: `text.lua` (moved from `main.lua`), `panel.lua`, `button.lua`,
  `window.lua` and `list.lua`. The game's own UI uses it, and so can a mod.
- **Out of scope:** mod discovery, ordering and distribution (a later milestone). M8 keeps everything a mod would replace as plain files.

### 3.9 Responsiveness (Proposal)

- **Retained drawing.** Quads persist; the UI touches only what changed (CK-197's rule, kept), and dragging a window is one offset call.
- **No work on idle updates.**
  - With a map, `frame_update` arrives at the update rate whether or not anything happens (`frame_api.rs`).
  - The library returns at once when the update has no pointer events, no size change and no relevant transitions. The completion hook
    then publishes nothing (`publish` "only when something changed").
- **A slow callback never stalls map input** (§3.12). It delays only the UI's own response, and its input waits in the bounded stash.
- **No engine debug counters.** Responsiveness is checked as M7 checked it: with the owner's visible run and the existing metrics records.

### 3.10 Headless runs and tests

- **Headless:** everything new is windowless-testable.
  - Groups, order, visibility, offset, clip and tint are tested on the scene's frame building and the backends' readback.
  - Routing and capture are tested on `CodekarlUi` with synthetic snapshots, as CK-198's hover tests are.
  - The widget library is tested in a UI VM with a fake `render`.
- **The UI rig** (`apps/codekarl/src/readout_tests.rs`, the `Readout` rig that `widget_tests.rs` and others use) runs the shipped
  `main.lua` and `lib/` in a UI VM over a scene that records what it is asked to do.
  - **Its `render` and `texture` stand-ins are strict** (CK-281, 2026-11-13; the owner: "fix the tests to make the stand-ins
    strict."). A call the real extension refuses is refused in the rig with the real message, so it fails the test as it would end
    the game. That covers the argument count and types, the rectangle and colour rules, the hit key and hit rectangles, a texture
    path, and a quad or group that was never created or is already destroyed.
  - **No rule is written twice.** Each stand-in calls the real host function (`render_api.rs`, `texture_api.rs`) on a real scene
    writer and a headless resource service, and records the call only when it was accepted. A refused call records nothing.
  - **The rig's names stay.** Scripts and expectations still see the rig's stable names (`q1`, `g1`, `t:<filename>`). The rig maps
    a name to the real handle it stands for before the call, and a returned handle back to its name.
    - A destroyed name stays mapped to its stale handle, so a later use reaches the real stale check.
    - A name the rig never gave out is passed as a handle from another scene or service, which the real extension refuses as one
      it never issued.
    - A refusal's message is the real one, unchanged: where it prints a handle, it prints the real token.
  - **The stand-ins:** `render.create_group`, `raise_groups`, `create_quad`, `set_hit`, `set_position`, `set_rect`, `set_tint`,
    `set_group_clip`, `set_group_offset`, `set_group_visible`, `destroy_group`, `destroy_quad`, and `texture.load`. Stand-ins for
    other extensions (`game`, `window`, `frame`) are not covered.
  - **Tests:** `every_readout_render_and_texture_standin_matches_the_real_refusal` runs each refused call against the real
    function and the stand-in and compares the results; `strict_readout_standins_keep_the_accepted_call_records` pins what an
    accepted call records. Making the rig strict found no bad call in the shipped scripts.
  - **Why:** CK-279's crash passed the tests because the rig's `set_hit` accepted any key (§3.13).
- **The real chain's rig** (`apps/codekarl/src/ui_link/group_tests.rs`, `Rig`) runs the shipped `main.lua` and `lib/` over the real
  render extension, with the engine's hit test choosing the key under the pointer.
  - **`Rig::deliver_game_time(snapshot)` returns only after the `game_time` callback has run** (CK-286, 2026-11-13). It publishes
    the snapshot and delivers a fixture frame, then delivers a second frame and waits for its answer.
  - **Why two frames:** the link posts `game_time` after the first frame's update, and its answer can still be pending when that
    frame returns. The second frame is queued behind `game_time`, so its answer means the callback has finished.
  - **What it fixed:** a test that read the UI straight after the helper could run before the callback. In CK-286's first batch
    `the_open_pause_label_reads_play_after_a_game_time_update` failed that way in the combined check and passed when the same
    tree was run again; the integration review named it a test race, not a product fault.
- **Window tests** run under the existing input layer, one on each backend, per slice that changes what is drawn or routed.

### 3.11 The place window and map clicks (Firm, owner Q4; mechanism Proposal)

- **Owner Q4:** "Place window": clicking a place's marker opens a window with its name, kind and rank. This is the first map selection.
- **A map click** is a gesture the map owns (§3.5) whose `Down` and `Up` are both retained and which **never became a drag**.
  - **The latch (r7, F1).** The map controller keeps a per-gesture flag, `dragged`, set at `Down` to false.
    - **It becomes true** the first time the anchor-to-current displacement (`drag_delta`, `map_app.rs`) is nonzero, that is, the first
      time the pointer crosses a whole map pixel from where the gesture began. **This counts even when the crop clamps the camera so that
      nothing visibly moves:** the gesture was a drag attempt.
    - **It never goes back to false.** A gesture that moves out and back to its start, so that `Drag.applied` is `(0, 0)` again at the
      `Up`, is still a drag and not a click.
    - The final displacement is not the criterion: it is net, not history (`map_app.rs`, `Drag.applied` holds only the latest total).
  - **Not clicks:** a cancelled gesture (reset), a gesture whose detail overflowed (`pointer_overflow`), and a gesture whose `Down` was
    lost. The §3.5 rules apply unchanged.
- **The hit** reuses CK-198's marker hit test (`PreparedMarkers::hit`, `map_app.rs` `hover_at`) at the `Up` position:
  - the location drawn on top there, from step 15;
  - none below step 15, and none between markers. A click on empty map selects nothing, and M8 has no deselect.
- **To the UI:**
  - `game.on_select(fn | nil)` registers the callback `game_select`, delivered by the UI link as `game_hover` is (latest wins, outside
    the reserved call place, retried at the next pass).
  - **The argument:** `{seq, id, name, kind, size}`:
    - `kind` is the location kind's stable **id** (`LocationKind.id`, `crates/map/src/scenario.rs`). The scenario data has no display
      name for kinds, and M8 adds none: the window shows the id, and display labels come with localisation or later data.
    - `size` is the location's authored size, 1–4 (`ck_map::Location.size`), which the owner calls rank;
    - `seq` is a click counter that increases with every map click that selects a place. A second click on the same place is a new
      selection, so a closed window can be reopened.
  - Two clicks before one delivery deliver only the later (latest wins).
- **The window:**
  - The library opens the place window, or raises it if open, and shows the latest selection: one place window, not one per place.
  - Escape and its close button close it.
  - It holds only data the scenario already has, so it is no gameplay.
### 3.12 Map input independent of the UI (Firm, owner Q6; mechanism Proposal)

- **The owner:** "keeping the map input and the ui seperate is important, i think we should require it". Map pan and zoom never wait on a
  UI Lua callback.
- **Today** (`crates/window/src/main_loop.rs`):
  - one scheduler opportunity per `[frame]` period posts at most one `frame_update`, and none while one is outstanding (`post_update`);
  - the snapshot is acknowledged only after an accepted post;
  - the map and the time controls consume it inside that post (`ui_link.rs`, `CodekarlUi::post`).
- **The input tick (proposal).** Every due scheduler opportunity becomes an input tick, whether or not an update is outstanding:
  1. the loop takes `mapper.snapshot()`;
  2. it calls a new `UiLink::input(&InputTick)` on the main thread, synchronously, which never waits. `InputTick` carries the tick's
     `dt`, the window metrics and the snapshot;
  3. it acknowledges the mapper at the snapshot's sequence, immediately and unconditionally;
  4. then, only if no update is outstanding, it posts `UiEvent::Update` as today, for the UI's own callback.
- **What `CodekarlUi::input` does at each tick, all on the main thread:**
  - **routes the pointer** (§3.5) against the UI's last published frame, keeping the capture state;
  - **updates the map controller** with the map's share: its routed pointer events and the map actions. Pan, zoom, hover (CK-198) and map
    clicks (§3.11) are computed here. The camera publication is unchanged;
  - **sends the time and save presses** to `SimControls` (`controls.rs`), so they act at their tick, not when the UI is next free;
    - **Since CK-297:** while the pause menu's key block is on, the tick first takes the blocked actions out of what the map
      and the simulation are given. The UI's share is not filtered (§3.15);
  - **appends the UI's share to its stash.**
- **The stash,** which is what the UI has not yet been given, is bounded:
  - routed UI pointer events, ordered, at most 64; when full the oldest is dropped and `overflow` is set;
  - the latest pointer position, `held` and `over`;
  - per action, the latest `held`, with `pressed` and `released` OR-ed since the last accepted delivery;
  - transitions, ordered, at most 256 (`ck-input`'s `TRANSITION_CAPACITY`); when full the oldest is dropped and `overflow` is set;
  - `reset`, OR-ed;
  - **since CK-314,** typed entries, ordered, at most 256 (`ck-input`'s `TYPED_CAPACITY`). When full the later ones are
    dropped and `typed_lost` is set. A tick with a newer `typed_epoch` discards the entries gathered before it (§3.19);
  - **since CK-309,** one key-capture result, the latest (§3.17).

  Its size is bounded by the action count (at most 64) plus 256 plus 64, and since CK-314 256 typed entries.
- **Delivery to the UI:**
  - `post(Update)` builds the `frame_update` table (`ui_link.rs`, `update_table`) **from the stash**.
  - The stash is cleared only when the VM accepted the post. A refused post leaves the stash for the next one.
  - `dt` and `elapsed` stay the time between accepted UI updates, as now.
- **Unchanged:**
  - the close action (the loop's `take_close_presses`, independent of acknowledgement);
  - the `[frame]` pacing;
  - eligibility: no ticks while unfocused, minimised or zero-sized, as no updates today;
  - latest-wins `game_time`/`game_hover`/`game_select` delivery;
  - the existing update metrics, which keep measuring UI deliveries.
- **The result:** with the UI callback stuck, the camera keeps panning and zooming at the tick rate, and time presses act. With the UI
  free, behaviour is as today plus routing.
- **Headless runs** have no loop and are unchanged.

### 3.13–3.29 Subsystems (extracted to `docs/ui/`)

Accepted post-M8 UI subsystem specifications have been moved verbatim into thematic files under `docs/ui/` to keep this document readable. Section numbers are preserved for existing cross-references:

| Sections | Topics | Document |
| --- | --- | --- |
| §3.13, §3.20 | Tooltips and the glossary (CK-270), glossary reader (CK-300) | [ui/tooltips-and-glossary.md](ui/tooltips-and-glossary.md) |
| §3.14–§3.16 | List bar & pickers (CK-295, CK-296), pause menu (CK-297), scroll bar (CK-299) | [ui/lists-and-menus.md](ui/lists-and-menus.md) |
| §3.17, §3.18 | Settings file (CK-298) and settings window (CK-301, CK-308, CK-310) | [ui/settings.md](ui/settings.md) |
| §3.19, §3.21, §3.22 | Typed text (CK-314), number field (CK-306), text field (CK-303) | [ui/text-and-fields.md](ui/text-and-fields.md) |
| §3.23, §3.24 | Save/load screen (CK-305) and debug layer (CK-335) | [ui/save-load-and-debug.md](ui/save-load-and-debug.md) |
| §3.25–§3.29 | Characters tab (CK-375), relations (CK-377), pop/life log (CK-378), go-to map (CK-381), culture window (CK-463) | [ui/screens-and-navigation.md](ui/screens-and-navigation.md) |

## 4. Packages and ownership

| Package | Change |
|---|---|
| `ck-render-2d` (+ `ck-gpu-metal`, `ck-gpu-vulkan` shaders) | Groups: order, visibility, offset, clip, hit regions in the frame; tint per quad |
| `ck-window` | The input tick: `UiLink::input`, acknowledgement at the tick, posting only the UI's update when free (§3.12) |
| `apps/codekarl` | `CodekarlUi::input`: map, controls and stash at the tick; the `frame_update` table from the stash; the `render` API calls; pointer routing and capture in `ui_link.rs`; hover suppression; `frame_update.pointer`; `game.control`; `[render] max_groups` |
| `ck-lua` | The rooted `require` for a VM (a VM option, not a game concept) |
| `scripts/ui/` | The widget library; the time bar, windows and theme use |
| `assets/ui/` | `theme.toml`, nine-slice and icon art; a white glyph set if tint replaces the coloured PNGs |

No new crate. No change to `ck-map`, `ck-sim` or the gameplay VM.

## 5. Milestone 8 slices (Proposal, dependency-ordered)

Every GPU slice lands on Metal and Vulkan together. "Windowless" means no GPU and no window.

### Slice 0: Map input independent of the UI (engine; owner Q6)

- The input tick in `ck-window`'s loop: `UiLink::input`, acknowledgement at every tick, and the UI's update posted only when free.
- `CodekarlUi::input`: the map controller and `SimControls` at the tick, and the UI stash with its caps.
- `frame_update` is built from the stash. There are no hit regions yet: every pointer event goes to the map, as today.
- **Done when:**
  - **windowless, `ck-window`** (fake backend, clock and link):
    - with an update outstanding, every due opportunity still calls `input` once and acknowledges the mapper;
    - no second update is posted while one is outstanding;
    - a key press reaches `input` exactly once;
  - **windowless, the application** (a real UI VM held mid-callback by the existing test `hold` extension, `vm.rs`):
    - while the UI is held, held pan keys and a drag move the camera at every tick;
    - a zoom-scroll zooms;
    - a time press reaches `SimControls` at its tick, exactly once;
    - after release, one `frame_update` carries every stashed transition in order, with the latches OR-ed;
    - 300 transitions while held keep the newest 256 and set `overflow`;
    - with the UI free, the existing CK-189/CK-193/CK-198 map, hover and controls tests pass unchanged;
  - **window tests, one on each backend,** under the input layer: with the UI VM held, injected pan keys move the map's camera (the
    existing map test observation); after release, the UI logs one update carrying the stashed transitions.

### Slice 1: Pointer routing to the UI

- Hit rectangles as a plain list published with the scene. Before groups exist, they are attached to the base group with `render.set_hit`.
- Routing and capture in `CodekarlUi::post`; map hover suppressed over the UI; `frame_update.pointer`.
- **Done when:**
  - a test UI script's rectangle receives a click, a drag starting on it does not pan the map, and a drag outside it does;
  - windowless cases:
    - capture holds through moves outside the rectangle;
    - `cancel` on reset, on the owner region's removal and on overflow with the button up;
    - a lost `Down` starts nothing;
    - each pointer event is routed once at its tick, and a UI-routed event reaches the UI exactly once across a refused and then an
      accepted post (from the stash);
    - routing during a held UI uses its last published frame, and a map-routed drag pans while the UI is held;
    - the 17th rectangle of a group and the 4,097th of the scene are refused;
    - map hover is suppressed over a region.

  Plus one window test on each backend.

### Slice 2: UI modules and the widget library (first half)

- The rooted `require` in `ck-lua`.
- `scripts/ui/lib/` with `text`, `panel`, `label` and `button`, where a button's hover and press come from `frame_update.pointer`.
- `main.lua` registers `frame.on_update`, relayouts on a size change and drops `WINDOW_WIDTH = 800`.
- `[ui] points_per_pixel` replaces `font_points_per_pixel` (owner Q3). The old key is refused, naming the new one.
- **The font without a scenario (r7).**
  - Today the font is loaded and the `font` extension installed only when `[game]` is configured (`lib.rs`, the `config.game.is_some()`
    branch).
  - The UI framework needs text without a game, so the font is loaded whenever a `ui` VM is configured, with the same startup refusal
    when it is missing or invalid.
  - `game` stays scenario-only.
- **Done when:** the library's layout is shown windowless as literal rectangles, and the tooltip flips against the real window width.

### Slice 3: The time-control bar (the first visible result)

- `game.control(name)`.
- A bar anchored top-left that replaces the readout's panel: the date and speed, plus buttons for pause, slower, faster and speeds 1–5.
- **Done when:** clicking the buttons changes the speed exactly as the keys do, a click on the bar never pans the map, and **the owner
  sees and uses it**.

### Slice 4: Scene groups (engine)

- Groups, `raise_group`/`raise_groups`/`lower_group`, visibility, offset and `max_groups` on both backends.
- **`set_group_clip` (absolute rectangle) on both backends (r7, F2: moved here from slice 6),** with hit regions intersected with the clip.
  Slice 5's windows need the chrome and clipped-content pair (§3.4).
- Hit rectangles move onto groups.
- **Done when:**
  - order, raising (including a multi-group raise in one publication), hiding and offsets are proven windowless and by readback on both
    backends;
  - **clipping:** a clipped group's quads are trimmed exactly at the clip, with destination and source both trimmed (readback); a clip is
    not moved by its group's offset; a hit rectangle outside its clip is not hit;
  - **the chrome and content pair:** one callback that sets both groups' offsets and the content clip publishes them in one frame.

### Slice 5: Windows

- `window.lua`: a title bar (drag to move, clamped), a close button, raise on click, and Escape closing the top window (§3.5, owner
  Q2).
- Map clicks and `game.on_select` (§3.11), and **the place window** as the first real window. A second window comes from the bar, for
  example the key bindings.
- **Done when:**
  - two windows overlap, raise, drag and close, and the map is never panned through a window;
  - a click on a marker opens the place window with its id, name, kind and size;
  - none of these opens it: a one-way pan, an **out-and-back drag** ending where it began, a drag clamped at the crop edge, a click on empty
    map, a reset or overflowed gesture;
  - dragging a window moves chrome, content and clip in one published frame.
  - one window test on each backend.

### Slice 6: Scroll lists

- `list.lua` with scroll-wheel scrolling, as a window's content group, on slice 4's clip.
- **Done when:**
  - a list longer than its window scrolls and clips exactly (readback);
  - an item scrolled out of view is not hit;
  - the scroll wheel over the list never zooms the map.

### Slice 7: Tint and theme

- After the owner's description (Q1) and the mock-up's approval:
- Per-quad tint on both backends.
- `theme.toml`, nine-slice art, the text palette and the white glyph set, after the owner approves a mock-up.
- **Done when:** readback shows tinted glyphs and the nine-slice at two UI scales, and the owner approves the look on the running game.

Slice 0 is the owner's precondition. Slices 1–3 are the small first visible result: a clickable time bar that does not fight the map.
Slices 4–7 give general windows.

## 6. Out of scope for M8

- Text entry, IME, clipboard and keyboard focus traversal.
- The right mouse button and context menus (the input layer has only the left button). *(Since CK-269 the middle and right buttons'
  presses and releases reach the UI, §3.5; nothing uses the right button, and there are still no context menus.)*
- Drag and drop between windows; docking; resizable windows.
- Rich text, several fonts or sizes, kerning, wrapping beyond single lines (labels are single lines; lists are many labels).
  *(Two smaller fonts came later, with CK-268: §2.4. A glossary explanation in a tooltip wraps at spaces, CK-270: §3.13.)*
- Animation and transitions.
- Localisation.
- Mod discovery and loading.
- Every gameplay window: economy, pops and markets (M9 onwards).
- Selection beyond the place window: deselect, multiple selection, and selecting anything but places.
- Saving window layout (owner Q5).
- Engine debug counters or a UI profiler.

## Revision history (historical)

The design session's revision notes, kept as a record.

**Superseded by the answers above:**
- r6's "Question 6 (map input coupling) is still open";
- r7's conditional "if Q6 is answered 'decouple'". It became slice 0.
- `owner-questions-r2.md`'s recommendation to keep the coupling, which the owner overrode.

> **r2** answers ck-reviewer-1's source questions (`47nv3r3wbue2bgctiesv7h92as`):
> 1. map input is coupled to UI acceptance (§3.1, owner question 6);
> 2. pointer capture, cancellation and overflow (§3.5);
> 3. a window as two flat groups made coherent by per-callback publication (§3.4).
>
> **r3** answers ck-reviewer-1's follow-up (`k4c6dbn8p42d4tbfcdcbfm3df2`, `kfup72feratkpfxhqt2tnn3t46`). Routing uses the latest
> **published** UI state, not a presented generation. The lead over the screen is disclosed (r4: with no wall-clock bound), and the r2 claim of equality
> with what is drawn is withdrawn (§3.5, "What routing sees").
>
> **r4** answers ck-reviewer-1's `er5gcr9mdfupvwbrhy9mf3wzb6`:
> - no wall-clock bound on the lead over the screen;
> - exactly-once delivery of retained pointer detail, with explicit overflow;
> - a finite cap on hit rectangles (§3.5).
>
> **r5** is r4 plus the two slice 1 coverage cases r4's reply announced but the file lacked: exactly-once delivery across a refused
> post, and the cap refusals.
>
> **r6** folds in the owner's answers (`owner-answers-r1.md`, relayed by ck-manager `9rp8b6s84pce4f4a6ity7nh25a`):
> - Q1: the owner will describe the look;
> - Q2: Escape closes the top window;
> - Q3: one `[ui] points_per_pixel`;
> - Q4: a place window opened by a marker click (new §3.11);
> - Q5: no saved layout.
>
> Question 6 (map input coupling) is still open. *(Historical: answered; see "Owner answers", 6.)*
>
> **r7** answers ck-reviewer-1's design review 1 (`ui-design-review-1-ck-reviewer-1.md`, `d87c9270`):
> - **F1:** a map click is decided by a per-gesture latch, not by the final displacement (§3.11).
> - **F2:** group clipping moves to slice 4, before windows.
> - **Notes:**
>   - `kind` is the kind's id;
>   - `game.control` never blocks;
>   - the font is available without a scenario (slice 2);
>   - if Q6 is answered "decouple", an engine slice comes before slice 1.
>
> **r8** folds in the owner's answer to Q6 (`owner-answers-r1.md`, relayed by ck-manager `wudakkajpktfda6bg9fjei4rm6`): "keeping the map
> input and the ui seperate is important, i think we should require it".
> - **Map input never waits on the UI:** new §3.12, and slice 0 before slice 1.
> - §3.1, §3.5 and §3.9 change with it: routing happens at the input tick, and the UI's share waits in a bounded stash.

## Provenance

- **Owner:** the M8 direction, 2026-11-07, `m8-design/owner-direction.md`, relayed by ck-manager's request `3bezbvb548iy9me4qd9bzjskce`.
- **ck-reviewer-1's design review 1** (`ui-design-review-1-ck-reviewer-1.md`, `d87c9270`), answered in r7.
- **The owner's answer to Q6,** relayed by ck-manager `wudakkajpktfda6bg9fjei4rm6`, folded in by r8.
- **ck-reviewer-1's source questions** on r1 (`47nv3r3wbue2bgctiesv7h92as`), answered in r2; the follow-up on routing generations,
  answered in r3; and the follow-up on the lead, exactly-once delivery and the hit-rectangle cap (`er5gcr9mdfupvwbrhy9mf3wzb6`), answered
  in r4.
- **The accepted tree** at CK-205. Every path cited was read in the root checkout on 2026-11-07.
- **The owner's approval of the slice plan** ("start"), 2026-11-07, relayed by ck-manager `iw9x9dv3i85rp2s3faqi84buin`.
- **ck-reviewer-1's design review 2** (`ui-design-review-2-ck-reviewer-1.md`, `2a7dea89`), approving r8.
- **Author:** ck-designer-1 (Claude, Class S).
