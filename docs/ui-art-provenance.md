# UI art: provenance

Where the UI's drawn art came from. The rule is the owner's (2026-11-11, on the goods icons): "you went off of basic shapes and not
your understanding of other games' icons, i dont want to accidently use an icon from another game". Art is composed from the plain
shape of the thing drawn, never from another game's or font's art, and each piece has a record saying how it was made.

This page holds the record for art that is in the tree and whose files point here. The statements about how a piece was made are its
author's record, moved here from the design round's notes; the files, hashes and checks named are in the accepted tree.

## Map layers icon (CK-387)

- **What it is:** the map layers button's seven-row grid in `assets/ui/theme/make_theme.py`, padded into the 9×11 `icon_layers.png`.
- **How it was made:** ck-worker-1 (Codex) drew two short horizontal bars and an upward chevron from plain shapes for this feature. No other game's icon or reference image was consulted.
- **Verification:** `make_theme.py --check` checks the generated image. The owner judges its appearance in the running game.

## The small and tiny fonts (CK-268)

- **What they are:** the fonts `small` (the round's "font B", a 9-row box) and `tiny` ("font C", an 8-row box), in
  `assets/ui/font/small.toml` and `tiny.toml`, with their glyph images in `assets/ui/font/small/` and `tiny/`
  (`docs/ui-design.md` §2.4).
- **Who drew them:** ck-designer-1 (Claude), for Codekarl, on 2026-11-12, in the UI polish round.
- **How:** every glyph (capitals, lower case, fada vowels, digits, superscripts, subscripts, punctuation, the middle dot and the
  replacement box) is a character grid, `#` for a set pixel and `.` for a clear one, written letter by letter from the plain shape of
  the character at that size, on the layout of the project's own standard font (`assets/ui/font/font.toml`).
  - The small font's superscripts and subscripts reuse the tiny font's 3×5 digits. The tiny font's own are new 3×4 grids.
  - The sample glyphs shown to the owner in the first round were kept unchanged.
- **What was not used:** no existing pixel font was opened, copied or used as a reference.
- **Limit:** at 3 to 4 pixels wide there are few ways to draw a letter, so some glyphs will match other small fonts by necessity, not
  by copying.
- **Approval:** the owner approved both full sets as drawn ("Both approved": freeze B and C as drawn;
  `.pipeline/coordination/ui-polish-design/owner-direction-tooltips-r4.md`).
- **The art record:** `assets/ui/font/tooltip-fonts-art.txt` (sha256 `d4bca9dff914caa652f539a0e5bb5bcb61269bc82e11c45cf44ea5119f325a00`) contains the originally approved art and the later degree sign, one grid per glyph. The two
  font files are that art padded to the box height, with a space added.
  - CK-424 added U+00B0 to these fonts and the standard font: ck-worker-3 (Codex) drew the raised ring from the plain shape of the degree sign, without copying another font. The existing glyphs were unchanged.
  - CK-438 adds U+2026 to all three fonts: ck-worker-1 (Codex) drew three baseline dots from the plain shape of an ellipsis, without copying another font; existing glyphs are unchanged. The proposed art record has sha256 `b24757ccaaa9d1586ac3fb34979f8727ea60285ffe18e5841cb136c2cc6087c0`; the code change awaits acceptance.
  - CK-737 adds U+00C6 (Æ), U+00E6 (æ), U+00F0 (ð) and U+00FE (þ) to all three fonts: the outside bug-hunt session (Claude, `claude-fable-5-2`) drew them on 2026-12-25, each composed from the plain shape of the letter and from the project's own A, E, a, e, b, p and o. No font was opened, copied or used as a reference. The owner approved them on 2026-12-25; existing glyphs are unchanged. The art record now has sha256 `bc231ce8e14689ebbf53e6189196e16df61035f94333ef015a1ac722ec7d50b7`.
  - A test (`apps/codekarl/src/font/tests/shipped_and_layout.rs`, `every_small_and_tiny_glyph_matches_the_frozen_art_after_box_padding`) checks every glyph of
    both files against it.
  - `assets/ui/font/make_font.py --check` fails when a glyph image differs from its font file.
- **The round's record:** `.pipeline/coordination/ui-polish-design/tooltips-provenance-r2.md` (sha256 `ab477469…`), which this
  section carries. The grids were first written in `mockups/tooltip_fonts_r1.py` in that folder.

## The unknown good icon (CK-287)

- **What it is:** the 9×9 image `assets/ui/goods/fallback/unknown.png`, a tan sack tied at the neck with a dark question mark. It
  is drawn for a good, or a herd's species, without its own icon (`docs/ui-design.md` §3.13).
- **Who drew it:** ck-designer-1 (Claude), for Codekarl, on 2026-11-13, in the UI polish round.
- **How:** it is a 9×9 grid of characters, one character a pixel and one letter a palette colour, composed from the plain shape of
  an everyday container: a sack tied at the neck. Two more grids were made the same way and not chosen: a square crate with a
  darker edge, and a rounded lump with a shaded corner.
  - The question mark is five pixels placed by hand on that grid: a two-pixel top, one pixel stepping right and down, one pixel
    back to the centre, and a dot below a one-pixel gap.
  - The colours are letters of the shipped goods icons' own palette (`assets/ui/goods/make_goods.py`).
- **What was not used:** no reference image, no image search, no image generator, no icon from any other game, and no glyph from
  any font, the project's own included.
- **Limit:** a question mark on a container is a common way to mark "unknown", and at 9×9 there are few ways to draw either, so the
  icon may resemble others by convergence. None was copied.
- **Approval:** the owner asked for "a questionmark over a ambiguous looking good"
  (`.pipeline/coordination/ui-polish-design/owner-direction-ui-tweaks-manager-r3.md`). After trying the variants on a mock-up the
  owner approved the sack: "the sack looks best, against my expectations, i approve the sack"
  (`owner-direction-ui-tweaks-designer-r5.md` in that folder). That replaced an earlier choice, the crate (`-designer-r4.md`).
- **The art** (`.` transparent; `T` `#c49a6c`, `t` `#8a6440`, `b` `#6b4522`, `k` `#2a221a`):

  ```
  ...TTT...
  ....b....
  ..TTTTT..
  .TTkkTTT.
  .TTTTkTT.
  .TTTkTTT.
  .TTTTTTT.
  .TTTkTTt.
  ..TTTtt..
  ```

  The three `T` at the top are the sack's gathered neck, the `b` under them its tie, and the `t` pixels at the lower right its
  shade.
- **In the tree:** the grid is `UNKNOWN` in `assets/ui/goods/make_goods.py`, which writes the image.
  - `make_goods.py --check` fails when the image differs or is missing, or when `fallback/` holds any other PNG.
  - A test (`apps/codekarl/src/theme.rs`, `unknown_good_art_check_requires_the_exact_single_fallback_image`) makes each of those
    three failures happen on a temporary copy of the goods folder.
- **The round's record:** `.pipeline/coordination/ui-polish-design/unknown-good-provenance-r2.md` (sha256 `7149a226…`), which this
  section carries. The three grids are in `mockups/unknown-good-art-r1.txt` (sha256 `c40ddbe2…`) in that folder, first typed into
  `mockups/make_unknown_good_r1.py`.

## The list bar's icons, direction marks and checkbox (CK-295)

- **What they are** (`docs/ui-design.md` §3.14), all in `assets/ui/theme/` and all white on clear, tinted by the theme when drawn:
  - `icon_filter.png` and `icon_sort.png`, the 9×11 icons of the two buttons under a list;
  - `sort_down.png` and `sort_up.png`, the 5×5 marks that show a sort's direction in the sort picker;
  - the filter picker's **checkbox**, which is not an image: `scripts/ui/lib/listbar.lua` draws it from stretched copies of
    `white.png`.
- **Who drew them:** ck-designer-4 (Claude), for Codekarl, on 2026-11-13, in the UI polish round's lists topic.
- **How:** each is a character grid typed by hand, `#` for a set pixel and `.` for a clear one, composed from plain geometric
  shapes at the size of the theme's own icons. The shapes are the everyday objects and signs the words name.
  - **filter** is a kitchen funnel, solid: a 9-wide rim, rows 7 and 5 wide under it, then a 3-wide spout cut at an angle.
  - **sort** is a 1-wide arrow pointing down (a stem and a 3-wide head) beside four bars 5, 4, 3 and 2 wide.
  - **The direction marks** are one arrow, pointing down and pointing up: a 1-wide stem and a 5-wide head.
  - **The checkbox** is a 7-pixel square outline one pixel thick. A ticked one holds a filled 3-pixel square at its centre.
- **What was not used:** no image, icon set, font or other game's art was opened, traced, copied or used as a reference.
- **Limit:** a funnel for "filter" and an arrow beside shortening bars for "sort" are common signs, and at 9×11 there are few
  ways to draw either, so the icons may resemble others by convergence. None was copied.
- **Approval:** the owner chose among drawn candidates on a mock-up page (`mockups/lists-r1.html` in
  `.pipeline/coordination/ui-polish-design/`).
  - The icons: "filter 1, sort 2" (`owner-direction-lists-designer4-r2.md`), the solid funnel and the arrow beside bars. Not
    chosen: the funnel as an outline, three centred bars, a plain thick arrow, and an up arrow beside a down arrow.
  - The checkbox: "i want the square" (`owner-direction-lists-designer4-r3.md`), over a tick mark.
  - The direction marks: the down mark was in the sort picker the owner chose on that page ("popup 3", the same file). Both
    marks are on the second page, `mockups/lists-r2.html`, the picture the owner had when saying "these look good, i approve
    them" (`owner-direction-lists-designer4-r5.md`).
- **The art:**

  ```
  filter       sort         sort_down   sort_up
  .........    .........    ..#..       ..#..
  #########    .#..#####    ..#..       .###.
  .#######.    .#.......    #.#.#       #.#.#
  ..#####..    .#..####.    .###.       ..#..
  ...###...    .#.......    ..#..       ..#..
  ...###...    .#..###..
  ...###...    .#.......
  ...###...    ###.##...
  ...##....    .#.......
  .........    .........
  .........    .........
  ```
- **In the tree:** the two icons are `filter` and `sort` in `ICONS`, and the two marks are `sort_down` and `sort_up` in `MARKS`,
  in `assets/ui/theme/make_theme.py`, which writes the four images.
  - `make_theme.py --check` fails when a committed image differs from what the script writes, or is missing or extra.
  - A test (`apps/codekarl/src/theme.rs`, `the_art_scripts_report_their_images_up_to_date`) runs that check.
- **The round's record:** `.pipeline/coordination/ui-polish-design/lists-provenance-designer4-r1.md` (sha256 `5b0a174a…`), which
  this section carries. The grids were first typed in `mockups/make_lists_r1.py` (sha256 `59bbddc6…`) in that folder, as `FUNNEL`,
  `ARROW_BARS`, `SMALL_DOWN` and `SMALL_UP`; the accepted grids are those, unchanged.

## The scroll bar (CK-299)

- **What it is** (`docs/ui-design.md` §3.16): not an image. `scripts/ui/lib/scrollbar.lua` draws it from two stretched copies
  of `assets/ui/theme/white.png`: a track 3 UI pixels wide in the theme's `track`, and on it a thumb of the same width in `dim`,
  or in `text` while the pointer is over it or it is dragged.
- **Who drew it:** ck-designer-1 (Claude), for Codekarl, on 2026-11-14, as three candidate looks on a mock-up page of the
  glossary reader (`mockups/glossary-reader-r2.html` in `.pipeline/coordination/ui-polish-design/`).
- **How:** plain rectangles only. No image, icon set or other game's scroll bar was opened, traced, copied or used as a
  reference.
- **Approval:** the owner chose the look "B2: grey thumb" among the three, and "Every scrolling list"
  (`owner-direction-glossary-reader-designer-r2.md`). Not chosen: B1, the thumb in the window's red outline colour; and B3, no
  track and a 2-pixel thumb.
- **The round's record:** `.pipeline/coordination/ui-polish-design/glossary-reader-provenance-r2.md` (sha256 `3d51af8a…`), which
  this section carries.

## The character screen's art (CK-375)

- **The colour icons** (`assets/ui/characters/*.png`, 55 of them: the 46 of the first tab and, from CK-377, the nine of the relations tab: tree, bowl,
  lock, handshake, fist, lovers, ghost, angry, star_pale): the owner-approved 9x9 set for the character window (owner r85-r87), frozen
  from the designer's `char_icons.py` (SHA-256 `86dc5a31bce827c29f656889a42de47fea41dbad39974040ff614cc0eeec485c`) into
  `assets/ui/characters/make_characters.py`, which writes the images. Each drawing is composed pixel by pixel from a plain object shape; none is
  copied or traced from another game or icon set. `make_characters.py --check` fails when a committed image differs from what the script writes,
  or is missing or extra.
- **The unknown portrait** (`unknown_card.png`, 32 pixels, and `unknown_header.png`, 48): a plain head and shoulders in white on a transparent
  cell, drawn in `make_characters.py` from rows of pixels (a head of rounded rows, a neck, shoulders that widen a pixel a row); the UI tints it with
  the theme's `dim` over a dark cell. It is the owner's placeholder (r64) until layered portraits exist.
- **The ledger's bust** (`assets/ui/theme/icon_characters.png`): a monochrome head and shoulders for the third tab and the third button of the
  closed bar (main-screen icons stay monochrome, owner r88-r89), drawn in `assets/ui/theme/make_theme.py` from plain shapes.
- **The colours** are theme entries (`assets/ui/theme.toml`): virtue pink and sin purple (r67), the four humours' own colours (r67, r68), the dark
  of a portrait cell and an icon tile, and the light chip. They are identity colours, not good and bad.

## Linen and hemp goods icons (CK-392)

- **What:** 9 × 9 pixel linen folded cloth with one fold line, and hemp rope coil, in `assets/ui/goods/make_goods.py` and its generated PNGs.
- **Who and how:** ck-worker-1 (Codex), 2026-11-23, drew both from plain pixel shapes using the existing goods palette. No other game's or icon set's artwork was viewed, copied or traced.
- **Review:** the owner judges the appearance in the running game. The generator's `--check` verifies the images.

## Stand-ins for hand milling (CK-877)

- **What:** oatmeal, barley flour and husks show the icons of oats, barley and straw, and hand milling that of mixed farming, by the lists in `scripts/ui/lib/goods_art.lua`. Nothing new was drawn.
- They stay until these goods have icons of their own.

## Bone and sheepskin goods icons (CK-802)

- **What:** 9 × 9 pixel icons of a slanted bone with a knuckle at each end and of a dried sheepskin with a tab at each corner, in
  `assets/ui/goods/make_goods.py` and generated PNGs.
- **Who and how:** ck-designer-4 (Claude) set the two grids from plain pixel shapes with the existing palette in the CK-802 spec, and
  ck-worker-11 (Claude), 2026-12-27, entered them as they stand there. No other game's or icon set's artwork was viewed, copied or traced.
- **Review:** the owner judges their appearance in the running game; the generator's `--check` verifies the images.

## Flax, woollen cloth and leather goods icons, weaving and tanning method icons (CK-812)

- **What:** `flax.png`, `woollen_cloth.png` and `leather.png` in `assets/ui/goods/`, 9 × 9, and `icon_method_weaving.png` and `icon_method_tanning.png` in `assets/ui/location/`, 9 × 11.
- **Who and how:** ck-designer-15 (Codex) set the three goods grids in the spec from plain shapes with the existing palette: a tied sheaf, a folded cloth and a rolled skin.
  ck-worker-12 (Claude, Opus 5.6) drew the two method icons on 2026-12-28 in `make_location.py`: an upright loom with a half-woven cloth, and a skin laced in a frame.
- No picture and no other game was looked at or copied. The owner judges the icons in play.

## Straw, brushwood and hewn timber goods icons (CK-495)

- **What:** 9 × 9 pixel icons of a tied truss of straw, a tied faggot of brushwood and a squared beam, in `assets/ui/goods/make_goods.py` and generated PNGs.
- **Who and how:** ck-worker-2 (Claude), 2026-12-05, drew the icons from plain pixel shapes using the existing palette. No other game's or icon set's artwork was viewed, copied or traced.
- **Review:** the owner judges their appearance in the running game; the generator's `--check` verifies the images.

## Hardwood and peat goods icons (CK-397)

- **What:** 9 × 9 hardwood logs and peat bricks in `assets/ui/goods/make_goods.py` and generated PNGs.
- **Who and how:** ck-worker-1 (Codex), 2026-11-23, drew the icons from plain pixel shapes using the existing palette. No other game's or icon set's artwork was viewed, copied or traced.
- **Review:** the owner judges their appearance in the running game; the generator's `--check` verifies the images.

## Horses (CK-396)

- **What:** the 9 × 9 horse head and neck in `assets/ui/goods/make_goods.py` and its generated PNG.
- **Who and how:** ck-worker-3 (Codex), 2026-11-23, drew it from plain pixel shapes using the existing palette. No other game or icon artwork was viewed, copied or traced.
- **Review:** the owner judges its appearance in the running game; the generator’s `--check` verifies the image.

## Event log icon (CK-418)

- **What:** a 9 × 11 monochrome lined page for the time bar, generated by `assets/ui/theme/make_theme.py`.
- **Who and how:** ck-worker-3 (Codex), 2026-11-24, drew the page and lines from plain pixel shapes. No other game or icon artwork was copied or traced.
- **Review:** the owner judges its appearance in the running game; the generator's `--check` verifies the image.

## Graph icon (CK-441)

- **What:** a 9 × 11 monochrome icon of two axes and a rising zigzag line, for the graph icons of the location tab and the time bar's graph
  button, generated by `assets/ui/theme/make_theme.py` as `icon_graph.png`. A line, not columns: the yield map mode's icon is already three
  rising columns.
- **Who and how:** ck-designer-8 (Claude) drew it pixel by pixel from plain shapes (`GRAPH_ICON` in
  `.pipeline/coordination/history-graphs/mockups/make_viewer_r1.py`, provenance `viewer-provenance-r1.md`); ck-worker-2 (Claude) copied those rows
  into the generator, 2026-11-27. No other game or icon artwork was copied or traced.
- **Series colours:** `series_1` to `series_6` in `assets/ui/theme.toml` are the dataviz reference dark categorical palette, validated on the body
  colour `#15110a` (`viewer-provenance-r1.md`).
- **Review:** the owner judges its appearance in the running game; the generator's `--check` verifies the image.

## Contract icons and colours (CK-476)

- **What:**
  - Three 9 × 11 monochrome icons generated by `assets/ui/theme/make_theme.py` (`icon_cow_head.png`, `icon_sack.png`, `icon_scroll.png`), each built from a seven-row shape padded into the 9 × 11 icon box.
  - A 9 × 9 wax seal drawn at runtime in `scripts/ui/lib/contract_document.lua` (`render_doc`) in the top-right corner of the contract document inside the ruled border.
- **Who and how:**
  - `cow_head` and `sack` come from the signed-off plain-shape grids by `ck-designer-4` in the design round's mock-up generator (`.pipeline/coordination/nobles-food/mockups/make_contracts_views_r2.py`), copied into `make_theme.py` by `ck-worker-7` (Gemini), 2026-12-10.
  - `scroll` was drawn from plain shapes by `ck-worker-7` (Gemini), 2026-12-10, as an outlined rectangle enclosing two three-pixel ink lines.
  - The wax seal was drawn from plain rectangles by `ck-worker-7` (Gemini), 2026-12-10: an octagonal 9 × 9 outer disc (`7×9` and `9×7` rects in `seal`), a `5×5` inner ring in `parchment_edge`, and a `3×3` centre in `seal`. No other game or icon artwork was copied or traced.
- **Colours:** `parchment`, `parchment_edge`, `ink`, `ink_dim`, `ink_red`, `ink_green`, `seal`, `security`, and `credit` in `assets/ui/theme.toml` carry the placeholder hex values fixed in `CK-476 §6`.
- **Review:** the owner judges their appearance in the running game; `make_theme.py --check` and `theme::tests::each_tile_png_equals_its_rule_pixel_for_pixel_and_no_other_png_is_there` verify the generated images.

## Elsewhere

- **The goods icons** (CK-267): `.pipeline/coordination/ui-polish-design/goods-icons-provenance-r1.md`; `docs/ui-design.md` describes
  the icons and their generator.

## Water, coastal, mineral and craft goods icons (CK-638, 2026-12-21)

- **What:** 22 new 9 × 9 pixel icons in `assets/ui/goods/make_goods.py` and generated PNGs:
  - 6 distinct fish icons (`white_fish`, `oily_fish`, `salmon`, `freshwater_fish`, `cured_fish`, and sinuous `eels`);
  - 5 coastal/water goods (`shellfish`, `seaweed`, `seabird_eggs`, `feathers`, `sea_salt`);
  - 11 mineral, stone and iron goods (`clay`, `stone`, `quarry_stone`, `limestone`, `bog_ore`, `shells`, `cut_stone`, `lime`, `charcoal`, `wrought_iron`, `iron_tools`).
- **Who and how:** Gemini Class S (`gemini-4-neon`), 2026-12-21, composed each 9 × 9 character grid from plain everyday shapes on Codekarl's muted goods palette (extended with 5 palette entries matching existing tones). No external game art, icon set, font, or reference image was viewed, copied, or traced. ck-worker-9 (Claude) ported the finished art to the accepted code without changing a pixel.
- **Approval & review:** Owner reviewed and approved all 22 goods icons on the native preview sheet (`.pipeline/coordination/side-fixes/water-location-icons-mockup.html`, 2026-12-21). `assets/ui/goods/make_goods.py --check` and `theme::tests::goods_icons_match_the_generator_and_the_fixed_ui_list` verify every generated image and confirm zero unknown-sack goods remain in `assets/game/economy.toml`.

## Location and production method icons (CK-638, 2026-12-21)

- **What:** Deterministic generator `assets/ui/location/make_location.py` producing all 42 9 × 11 PNGs in `assets/ui/location/`:
  - Preserves all 10 earlier approved icons (`icon_demesne.png` plus `coastal_subsistence`, `demesne_farming`, `mixed_farming`, `monastic_farming`, `monastic_fishing`, `split`, `turf_cutting`, `wood_focus`, `woodcutting`) with exact decoded RGBA pixel parity.
  - Adds all 32 previously missing production method icons (`sea_fishing`, `river_fishing`, `pond_fishing`, `shore_gathering`, `seabird_fowling`, `cattle_herding`, `sheep_herding`, `pig_keeping`, `horse_herding`, `butchering`, `milking`, `shearing`, `monastic_garden`, `beekeeping`, `brewing`, `mead_making`, `butter_making`, `cheese_making`, `salt_boiling`, `fish_curing`, `meat_salting`, `clay_digging`, `stone_gathering`, `quarrying`, `limestone_quarrying`, `bog_ore_digging`, `hewing`, `dressing`, `lime_burning`, `charcoal_burning`, `smelting`, `smithing`).
- **Who and how:** Gemini Class S (`gemini-4-neon`), 2026-12-21, composed each new 9 × 11 grid from plain shapes matching the existing method icons' palette and visual grammar. No external game art, icon set, or reference image was viewed, copied, or traced. ck-worker-9 (Claude) ported the finished art without changing a pixel.
- **Approval & review:** Owner reviewed and approved all 32 method icons on `.pipeline/coordination/side-fixes/water-location-icons-mockup.html` (2026-12-21). `assets/ui/location/make_location.py --check`, `theme::tests::the_art_scripts_report_their_images_up_to_date`, `theme::tests::goods_icons_match_the_generator_and_the_fixed_ui_list`, and `ui_link::location_tests::cards::location_method_and_demesne_art_matches_the_approved_pixels` verify every icon and confirm every method in `assets/game/economy.toml` resolves to a real `9×11` PNG.
- **Boiling house (CK-809), 2026-12-28.** ck-worker-11 (Claude, Opus 5.6) drew `icon_method_bone_boiling.png` in `make_location.py` on the same 9 × 11 grid and palette, from plain shapes: a bone above
  a round pot on a fire. No picture was looked at or copied.
