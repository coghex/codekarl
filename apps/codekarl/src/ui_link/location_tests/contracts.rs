//! Headless UI and real-view contract tests for CK-476 r7 §5 (no window test groups).

use super::character_relations::RELATIONS;
use super::characters::{
    CHARACTERS, card_point, click, note_line, open_characters, screen_tab_point,
};
use super::*;
use ck_economy::contracts::{
    BundleItem, Contract, Direction, OrderedBundle, Period, PrincipalPart, Resource, Schedule,
    TermCarry, TermItem,
};
use ck_sim::{Canonical, Date, GameTime};
use std::sync::Arc;

const POP: &str = r#"
local function pop_row(kind, workers, dependents, food_days, nec, nic, lux, sat, eq, births, deaths)
  return {kind = kind, culture = "ulaid", religion = "christianity", workers = workers, dependents = dependents, employed = 0,
    unemployed = workers, food_days = food_days, food = {{good = "oats", units = workers, unit = "bushel", share_pm = 1000}},
    necessities = nec, niceties = nic, luxuries = lux, satisfaction = sat, equilibrium = eq, births = births, deaths = deaths,
    basic_housing = 0, makeshift_housing = 0, crowding_pm = false}
end
local function ailech(revision)
  local base = {}
  for key, value in pairs(VIEWS[1].rowan) do base[key] = value end
  base.id = "ailech"
  base.pops = {pop_row("noble", 34, 58, 214, 1000, 700, 300, 62, 58, 1, 0), pop_row("noble", 12, 20, 40, 810, 455, 8, -12, 5, 2, 3)}
  return base
end
VIEWS[1].ailech = ailech(1)
place_data[#place_data + 1] = {id = "ailech", name = "Ailech", kind = "town", size = 3}
local SLOT = {[1] = {[1] = 1, [2] = 1, [3] = 0, [4] = 1, [5] = 0}}
game.character_pop = function(id, revision)
  local slots = SLOT[revision]
  local list = {}
  for _, c in ipairs(CH[revision]) do
    if slots[c.id] == slots[id] then list[#list + 1] = c end
  end
  return {place = "ailech", slot = slots[id], characters = list}
end
game.character_log = function() return {} end
"#;

const OPEN: [&str; 3] = [
    "ctime(1, 1, 0) announce_bars()",
    "announce_cards() announce_ledger_origin()",
    "announce_screen() announce_screen_tabs() forget_drawn()",
];

fn steps_after_open<'a>(after: &[&'a str]) -> Vec<&'a str> {
    OPEN.iter().chain(after.iter()).copied().collect()
}

fn point_of(rig: &Rig, prefix: &str) -> (f64, f64) {
    let line = note_line(rig, prefix);
    let mut values = line[prefix.len()..].split_whitespace();
    (
        values.next().unwrap().parse().unwrap(),
        values.next().unwrap().parse().unwrap(),
    )
}

fn open_pop(rig: &mut Rig, card: usize) {
    open_characters(rig);
    let (x, y) = card_point(rig, card);
    click(rig, x, y);
    rig.opened();
    let (x, y) = screen_tab_point(rig, "pop");
    click(rig, x, y);
    rig.opened();
}

fn shipped_economy_and_rules() -> (ck_economy::EconomyState, ck_economy::Rules) {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let (state, _) = crate::testing::shared_shipped_economy(0);
    let rules = crate::game::economy::load_rules(&assets).unwrap().unwrap();
    (state, rules)
}

fn d(year: u16, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day,
        hour: 12,
    }
}

fn find_pop(state: &ck_economy::EconomyState, place_id: &str, kind: &str) -> (usize, usize, u64) {
    let pi = state
        .places
        .iter()
        .position(|p| p.id == place_id)
        .unwrap_or_else(|| panic!("missing place {place_id}"));
    let pop_i = state.places[pi]
        .pops
        .iter()
        .position(|pop| pop.kind == kind)
        .unwrap_or_else(|| panic!("missing pop {kind} at {place_id}"));
    (pi, pop_i, state.places[pi].pops[pop_i].id)
}

fn empty_directions() -> Vec<Direction> {
    Vec::new()
}

fn custom_prelude(extra: &str) -> String {
    format!(
        r"{CHARACTERS}{RELATIONS}{POP}
drawn_quads = {{}}
do
  local real_create = render.create_quad
  render.create_quad = function(spec)
    drawn_quads[#drawn_quads + 1] = spec
    return real_create(spec)
  end
end
function forget_quads() drawn_quads = {{}} end
{extra}
"
    )
}

fn actual_place_fn(
    rules: &ck_economy::Rules,
    revisions: &[(u64, &ck_economy::EconomyState, Date)],
    place_ids: &[String],
) -> ck_lua::HostFunction {
    let cache = Arc::new(crate::game_api::ViewCache::default());
    for &(revision, state, date) in revisions {
        cache.post(
            revision,
            Arc::new(crate::game::view::build(
                Some(rules),
                state,
                place_ids,
                date,
            )),
        );
    }
    crate::game_api::place_function(
        cache,
        Vec::new(),
        crate::place_names::PlaceNameSetting::default(),
    )
}

const STATUS_CHECK_LUA: &str = r##"
local clergy_view = window.actual_place("__CLERGY_PLACE__", 1)
local ailech_view = window.actual_place("ailech", 1)
local clergy_pop = clergy_view.pops[__CLERGY_IDX__ + 1]
local peasant_pop = ailech_view.pops[__PEASANT_IDX__ + 1]
assert(clergy_pop.status == false, "clergy has no status profile")
assert(type(clergy_pop.security) == "table" and type(clergy_pop.credit) == "table", "clergy has security and credit")

local pop_tab = require("lib.character_pop")
local cards_lib = require("lib.cards")
local draw = require("lib.draw")
local theme = require("lib.theme")
local windows = require("lib.window")

local function inspect_pop(label, pop_data)
  forget_drawn()
  local w = windows.new{title = label, kind = "social", outer_width = 220 * 2, outer_height = 400 * 2, x = 0, y = 0}
  local kit = {
    section = function(height, draw_fn)
      return {height = height, draw = function(group, _, y)
        local result = draw.view()
        draw_fn(result, group, y // 2)
        return result
      end}
    end,
    heading = function(result, group, x, y, inner, title) draw.text(result, group, x, y, title, theme.colour("term")) end,
    subject = {id = 0},
    open = function() end,
    open_place = function() end,
  }
  local items = pop_tab.sections(pop_data, 200, kit)
  local stack = cards_lib.new{window = w, x = 0, y = 0, width = w.content_width, height = w.content_height, gap = 3, items = items}
  local sec_tick, has_sec_bar, has_cred_bar, status_hd = false, false, false, false
  for _, r in ipairs(drawn_rects) do
    if r.colour == "#e0b84f" and r.width == 1 and r.height == 7 then sec_tick = true end
    if r.colour == theme.colour("security") then has_sec_bar = true end
    if r.colour == theme.colour("credit") then has_cred_bar = true end
  end
  for _, t in ipairs(drawn_texts) do
    if t.text == "status" then status_hd = true end
  end
  assert(status_hd and sec_tick and has_sec_bar and has_cred_bar, label .. ": expected status heading, security tick/bar, credit bar")
  local tips = {}
  for _, item in ipairs(items) do
    for _, hit in ipairs(item.hits or {}) do
      if hit.part ~= nil and tips[hit.part] == nil then
        local content = hit.tip ~= nil and hit.tip() or hit.content
        local words = {}
        for _, line in ipairs(content or {}) do
          if type(line) == "string" then words[#words + 1] = line
          elseif type(line) == "table" then
            local s = ""
            for _, seg in ipairs(line) do s = s .. (seg.text or "") end
            words[#words + 1] = s
          end
        end
        tips[hit.part] = table.concat(words, "\n")
      end
    end
  end
  stack:destroy()
  w:close()
  return tips
end

-- 1. Character-screen pop tab view for clergy (no status) and peasant (below minimum credit)
local clergy_tips = inspect_pop("clergy_char_tab", {
  pop = clergy_pop, place = "__CLERGY_PLACE__", place_name = "__CLERGY_PLACE__", slot = __CLERGY_IDX__, revision = 1, characters = {},
})
assert(clergy_tips.security:find("base 50", 1, true), "clergy security tooltip lists base 50")
assert(not clergy_tips.credit:find("minimum to seek:", 1, true), "clergy has no clientship minimum line")

-- 2. Location detail pop panel view for the same clergy pop
forget_drawn()
local panel_detail = require("lib.location_detail").new{
  view = {width = 1800, height = 900}, top = function() return 0 end, open_character = function() end, on_go = function() end,
}
panel_detail:open("pop", "__CLERGY_PLACE__", "__CLERGY_PLACE__", __CLERGY_IDX__ + 1, 1, 1, 0)
local detail_has_status, detail_has_sec, detail_has_cred, detail_tick = false, false, false, false
for _, t in ipairs(drawn_texts) do if t.text == "status" then detail_has_status = true end end
for _, r in ipairs(drawn_rects) do
  if r.colour == theme.colour("security") then detail_has_sec = true end
  if r.colour == theme.colour("credit") then detail_has_cred = true end
  if r.colour == "#e0b84f" and r.width == 1 and r.height == 7 then detail_tick = true end
end
assert(detail_has_status and detail_has_sec and detail_has_cred and detail_tick,
  "location detail pop panel shows status heading, security bar+tick and credit bar for clergy")
panel_detail:close()

-- 3. Gaelic peasant below minimum still sees minimums in credit tooltip and security modifiers
local peasant_tips = inspect_pop("peasant_char_tab", {
  pop = peasant_pop, place = "ailech", place_name = "Ailech", slot = __PEASANT_IDX__, revision = 1, characters = {},
})
assert(peasant_tips.security:find("base 50", 1, true), "peasant security lists base 50")
if #(peasant_pop.security.modifiers or {}) > 0 then
  assert(peasant_tips.security:find("protection (", 1, true) or peasant_tips.security:find("strength", 1, true),
    "peasant security tooltip lists modifier lines: " .. tostring(peasant_tips.security))
end
assert(peasant_tips.credit:find("credit 15/100", 1, true), "peasant credit tooltip shows 15/100")
assert(peasant_tips.credit:find("free clientship 30", 1, true) and peasant_tips.credit:find("base clientship 20", 1, true),
  "Gaelic peasant below minimum still sees both minimums: " .. tostring(peasant_tips.credit))
note("status_sec_cred_ok")
"##;

#[test]
fn status_section_shows_security_and_credit_with_wanted_tick_and_clergy_without_status() {
    let (mut state, rules) = shipped_economy_and_rules();
    let clergy_place_id = state
        .places
        .iter()
        .find(|place| place.pops.iter().any(|pop| pop.kind == "clergy"))
        .expect("a shipped place with clergy")
        .id
        .clone();
    let (clergy_pi, clergy_idx, _) = find_pop(&state, &clergy_place_id, "clergy");
    let (_, peasant_idx, peasant_id) = find_pop(&state, "ailech", "peasant");
    state
        .contracts
        .credit
        .insert(peasant_id, ck_economy::contracts::Credit::new(150).unwrap());
    assert!(
        state.places[clergy_pi].pops[clergy_idx]
            .consumption
            .status
            .is_none(),
        "shipped clergy has no status profile"
    );

    let place_ids: Vec<String> = state.places.iter().map(|p| p.id.clone()).collect();
    let actual_place = actual_place_fn(&rules, &[(1, &state, d(768, 10, 10))], &place_ids);
    let check = STATUS_CHECK_LUA
        .replace("__CLERGY_PLACE__", &clergy_place_id)
        .replace("__CLERGY_IDX__", &clergy_idx.to_string())
        .replace("__PEASANT_IDX__", &peasant_idx.to_string());

    let script = script_with_prelude(
        &custom_prelude(&format!(
            "place_data[#place_data + 1] = {{id = '{clergy_place_id}', name = '{clergy_place_id}', kind = 'town', size = 2}}\nlocal orig_place = game.place\ngame.place = function(id, rev)\n  if id == '{clergy_place_id}' or id == 'ailech' then return window.actual_place(id, rev) end\n  return orig_place(id, rev)\nend"
        )),
        &[&format!("ctime(1, 1, 0)\n{check}")],
    );
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.opened();
    assert!(notes(&rig).iter().any(|l| l == "status_sec_cred_ok"));
}

const KEEPER_AND_LOAN_CHECK_LUA: &str = r#"
local docs = require("lib.contract_document")
local theme = require("lib.theme")

local function tip_text(lines)
  local out = {}
  for _, l in ipairs(lines) do
    if type(l) == "string" then out[#out + 1] = l
    else
      local s = ""
      for _, seg in ipairs(l) do s = s .. (seg.text or "") end
      out[#out + 1] = s
    end
  end
  return table.concat(out, "\n")
end

local function doc_texts_and_rects(c)
  forget_drawn()
  forget_quads()
  local doc = docs.open{contract = c, revision = 1, world = 0}
  local texts = {}
  for _, t in ipairs(drawn_texts) do texts[#texts + 1] = t.text end
  local has_green_bar = false
  for _, r in ipairs(drawn_rects) do
    if r.colour == theme.colour("ink_green") then has_green_bar = true end
  end
  doc:close()
  return table.concat(texts, "\n"), has_green_bar, drawn_texts
end

-- Keeper's debt before and after reload, and 25 - 7 equivalence:
local ailech_1 = window.actual_place("ailech", 1)
local ailech_2 = window.actual_place("ailech", 2)
local cashel_2 = window.actual_place("cashel", 2)
local debt1, debt2, debtb
for _, c in ipairs(ailech_1.pops[__NOBLE_IDX__ + 1].contracts) do if c.number == __DEBT_NUM__ then debt1 = c end end
for _, c in ipairs(ailech_2.pops[__NOBLE_IDX__ + 1].contracts) do if c.number == __DEBT_NUM__ then debt2 = c end end
for _, c in ipairs(cashel_2.pops[__CASHEL_NOBLE_IDX__ + 1].contracts) do if c.number == __DEBT_B__ then debtb = c end end
assert(debt1 ~= nil and debt2 ~= nil and debtb ~= nil)
assert(docs.icon_texture(debt1.icon) == "ui/theme/icon_scroll.png", "debt icon is scroll")
for _, d_obj in ipairs({debt1, debt2, debtb}) do
  local tt = tip_text(docs.tooltip(d_obj))
  assert(tt:find("owed now 18.00", 1, true) and tt:find("repaid so far 7.00", 1, true), "debt tooltip: " .. tt)
  assert(tt:find("since 5 October 768, no fixed end", 1, true), "debt tooltip since date: " .. tt)
  local body, has_bar = doc_texts_and_rects(d_obj)
  assert(not has_bar, "debt document has no timeline bar")
  assert(body:find("owes now 18", 1, true) and body:find("repaid so far 7", 1, true) and body:find("wages booked in all 25", 1, true),
    "debt doc values: " .. body)
  assert(body:find("since 5 October 768, no fixed end", 1, true), "debt timeline")
  assert(not body:find("if he fails", 1, true), "debt has no if-he-fails section")
  assert(body:find("at death", 1, true)
    and body:find("written off", 1, true)
    and body:find("debt is cancelled", 1, true),
    "debt at-death lines: " .. body)
end

-- Armagh opening loan (40 bushels oats, empty initial, neutral "the loan", no custom, no consequence):
local armagh = window.actual_place("armagh", 1)
local armagh_loan = armagh.pops[__ARMAGH_PEASANT_IDX__ + 1].contracts[1]
assert(docs.icon_texture(armagh_loan.icon) == "ui/theme/icon_sack.png", "loan icon is sack")
local loan_body, _, loan_drawn = doc_texts_and_rects(armagh_loan)
assert(loan_body:find("the lender gives", 1, true) and loan_body:find("the borrower gives", 1, true), "loan halves")
assert(loan_body:find("the loan: 40 bushels", 1, true), "Armagh loan shows the loan: 40 bushels: " .. loan_body)
local lender_x, borrower_x, principal_x
for _, t in ipairs(loan_drawn) do
  if t.text == "the lender gives" then lender_x = t.x end
  if t.text == "the borrower gives" then borrower_x = t.x end
  if t.text:find("the loan: 40 bushels", 1, true) then principal_x = t.x end
end
assert(lender_x ~= nil and borrower_x ~= nil and principal_x ~= nil and principal_x >= borrower_x and principal_x > lender_x,
  "Armagh loan principal appears in the borrower (right) half")
assert(not loan_body:find("at the start", 1, true), "Armagh loan has no at the start")
assert(not loan_body:find("carried", 1, true), "Armagh loan has no carried-over wording")
assert(not loan_body:find("custom", 1, true), "loan has no custom")
assert(not loan_body:find("if he fails", 1, true), "shipped loan shows no consequence line")

-- Cashel base clientship: cow_head icon, Gaelic custom, sections and exact consequences:
local cashel = window.actual_place("cashel", 1)
local cashel_client
for _, c in ipairs(cashel.pops[__CASHEL_NOBLE_IDX__ + 1].contracts) do if c.kind == "base_clientship" then cashel_client = c end end
assert(cashel_client ~= nil and docs.icon_texture(cashel_client.icon) == "ui/theme/icon_cow_head.png")
local cli_body = doc_texts_and_rects(cashel_client)
local cli_flat = cli_body:gsub("%s+", " ")
assert(cli_flat:find("base clientship, by Gaelic custom", 1, true), "clientship custom heading: " .. cli_body)
assert(cli_flat:find("the lord gives", 1, true) and cli_flat:find("at the start", 1, true)
  and cli_flat:find("throughout", 1, true) and cli_flat:find("if he fails", 1, true), "lord sections")
assert(cli_flat:find("if he moves out of his client's range: he forfeits the contract and what he gave", 1, true),
  "lord forfeit line: " .. cli_body)
assert(cli_flat:find("the client gives", 1, true) and cli_flat:find("each month", 1, true)
  and cli_flat:find("each winter", 1, true) and cli_flat:find("each harvest", 1, true)
  and cli_flat:find("at the end", 1, true), "client sections")
assert(cli_flat:find("if he moves out of his lord's range, or a merge leaves him with more lords than he may have", 1, true),
  "client close-out line: " .. cli_body)
assert(cli_flat:find("1 March 765 - 1 March 772", 1, true), "end date is last due date: " .. cli_body)
assert(cli_flat:find("credit 50", 1, true) and not cli_flat:find("credit 85", 1, true),
  "clientship footer shows client credit (50), not lord credit (85): " .. cli_body)
local cli_points = (tip_text(docs.tooltip(cashel_client)) .. "\n" .. cli_flat .. " "):gsub("%s+", " ")
assert(cli_points:find("protection +25; ", 1, true) and cli_points:find("protection: +25 security", 1, true)
  and cli_points:find("credit 50 ", 1, true), "whole points have no decimal: " .. cli_points)

-- What becomes of the fief at the end (CK-710): the base client keeps it, the free client's may stay under a new contract.
local function flat_doc(c) return (doc_texts_and_rects(c):gsub("%s+", " ")) end
local function free_contract(place)
  for _, c in ipairs(place.pops[__NOBLE_IDX__ + 1].contracts) do if c.kind == "free_clientship" then return c end end
end
local function fief(c)
  for _, dir in ipairs(c.directions) do if #dir.final_payment > 0 then return docs.bundle_text(dir.final_payment) end end
end
local lord_line = "if he moves out of his client's range: he forfeits the contract and what he gave"
local settled = "each due is settled by whoever owes it, and what cannot be paid becomes a loan or is written off"
local base_fief = fief(cashel_client)
assert(cashel_client.fief_end == "kept" and base_fief:find("^%d+ cattle$"), "base: " .. tostring(cashel_client.fief_end) .. " " .. base_fief)
assert(cli_flat:find("at the end keeps " .. base_fief .. ", not owed back", 1, true), "base end line: " .. cli_flat)
assert(cli_flat:find("than he may have: " .. base_fief .. " are owed back, " .. settled, 1, true), "base fails line: " .. cli_flat)
assert(cli_flat:find("each harvest labour on the demesne (" .. cashel_client.harvest_labour_days .. " worker-days each in Aug and Sep)", 1, true),
  "harvest line names both months: " .. cli_flat)

local free = free_contract(ailech_1)
local free_fief, free_doc = fief(free), flat_doc(free)
assert(free.fief_end == "given_back" and free_fief:find("^%d+ cattle$"), "free: " .. tostring(free.fief_end))
assert(free_doc:find("at the end " .. free_fief .. ", less those kept under a new contract", 1, true), "free end line: " .. free_doc)
assert(not free_doc:find("they stay", 1, true) and not free_doc:find("keeps", 1, true), "free promises nothing: " .. free_doc)
assert(free_doc:find(free_fief .. " are owed back, " .. settled, 1, true), "free fails line: " .. free_doc)
assert(free_doc:find(lord_line, 1, true), "the lord's line stays: " .. free_doc)

local one = free_contract(window.actual_place("ailech", 3))
local one_doc = flat_doc(one)
assert(one_doc:find("at the end 1 cow, unless kept under a new contract", 1, true), "one head: " .. one_doc)
assert(one_doc:find("1 cow is owed back, " .. settled, 1, true), "one head fails line: " .. one_doc)

assert(armagh_loan.fief_end == "no_fief" and debt1.fief_end == "no_fief", "a loan and a debt have no fief")
for _, other in ipairs({flat_doc(armagh_loan), flat_doc(debt1)}) do
  assert(not other:find("owed back", 1, true) and not other:find("new contract", 1, true) and not other:find("at the end", 1, true),
    "no word of a fief: " .. other)
end
note("r7_real_contracts_ok")
"#;

#[test]
fn keeper_debt_and_armagh_loan_and_custom_icons_match_r7_spec_through_reload() {
    let (mut state, rules) = shipped_economy_and_rules();
    let (_, noble_idx, noble_id) = find_pop(&state, "ailech", "noble");
    let (_, _, peasant_id) = find_pop(&state, "ailech", "peasant");
    let made = d(768, 10, 5);
    let debt_num = state
        .contracts
        .add_keeper_debt(peasant_id, noble_id, made, 20_000)
        .unwrap();
    assert_eq!(
        state
            .contracts
            .keeper_debts
            .get_mut(&debt_num)
            .unwrap()
            .repay(7_000),
        Some(false)
    );
    state
        .contracts
        .add_keeper_debt(peasant_id, noble_id, made, 5_000)
        .unwrap();

    let (_, cashel_noble_idx, cashel_noble_id) = find_pop(&state, "cashel", "noble");
    let (_, _, cashel_peasant_id) = find_pop(&state, "cashel", "peasant");
    state.contracts.credit.insert(
        cashel_noble_id,
        ck_economy::contracts::Credit::new(850).unwrap(),
    );
    state.contracts.credit.insert(
        cashel_peasant_id,
        ck_economy::contracts::Credit::new(500).unwrap(),
    );
    let debt_b = state
        .contracts
        .add_keeper_debt(cashel_peasant_id, cashel_noble_id, made, 25_000)
        .unwrap();
    assert_eq!(
        state
            .contracts
            .keeper_debts
            .get_mut(&debt_b)
            .unwrap()
            .repay(7_000),
        Some(false)
    );

    let restored = ck_economy::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let mut one_head = state.clone();
    for direction in one_head
        .contracts
        .records
        .values_mut()
        .filter(|record| record.kind == "free_clientship" && record.parties[0] == noble_id)
        .flat_map(|record| &mut record.directions)
    {
        direction
            .initial
            .iter_mut()
            .chain(direction.final_payment.iter_mut())
            .for_each(|item| item.value = 1);
    }
    let place_ids = vec![
        "ailech".to_owned(),
        "cashel".to_owned(),
        "armagh".to_owned(),
    ];
    let today = d(768, 10, 10);
    let actual_place = actual_place_fn(
        &rules,
        &[
            (1, &state, today),
            (2, &restored, today),
            (3, &one_head, today),
        ],
        &place_ids,
    );
    let (_, armagh_peasant_idx, _) = find_pop(&state, "armagh", "peasant");

    let check = KEEPER_AND_LOAN_CHECK_LUA
        .replace("__NOBLE_IDX__", &noble_idx.to_string())
        .replace("__CASHEL_NOBLE_IDX__", &cashel_noble_idx.to_string())
        .replace("__ARMAGH_PEASANT_IDX__", &armagh_peasant_idx.to_string())
        .replace("__DEBT_NUM__", &debt_num.to_string())
        .replace("__DEBT_B__", &debt_b.to_string());

    let script = script_with_prelude(
        &custom_prelude(
            "place_data[#place_data + 1] = {id = 'tara', name = 'Tara', kind = 'town', size = 2}\nplace_data[#place_data + 1] = {id = 'cashel', name = 'Cashel', kind = 'town', size = 2}",
        ),
        &[&format!("ctime(1, 1, 0)\n{check}")],
    );
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.opened();
    assert!(notes(&rig).iter().any(|l| l == "r7_real_contracts_ok"));
}

struct TimelineFixtureIds {
    peasant_idx: usize,
    tara_peasant_idx: usize,
    n901: u64,
    n902: u64,
    n903: u64,
    n904: u64,
    n905: u64,
    n906: u64,
    n907: u64,
}

fn insert_tiny_principal_contract(
    state: &mut ck_economy::EconomyState,
    rules: &ck_economy::Rules,
    lender_pop: u64,
    borrower_pop: u64,
    start: Date,
) -> u64 {
    let cattle = Resource::Herd(
        u32::try_from(
            rules
                .herd_species
                .iter()
                .position(|s| s.animal == "cattle")
                .unwrap(),
        )
        .unwrap(),
    );
    state
        .contracts
        .insert(Contract {
            kind: "loan".into(),
            parties: [lender_pop, borrower_pop],
            start: GameTime::from_date(start).unwrap().hours(),
            number: 0,
            schedule: Schedule::new(start, Period::Monthly, Some(12)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 1,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: OrderedBundle::default(),
                principal: OrderedBundle::new(vec![BundleItem {
                    resource: cattle,
                    value: PrincipalPart {
                        millionths: 333,
                        rounded: true,
                    },
                }])
                .unwrap(),
                rate_pm: 0,
                term_due_once: false,
            }],
        })
        .unwrap()
}

fn insert_open_oath(state: &mut ck_economy::EconomyState, parties: [u64; 2], start: Date) -> u64 {
    state
        .contracts
        .insert(Contract {
            kind: "open_oath".into(),
            parties,
            start: GameTime::from_date(start).unwrap().hours(),
            number: 0,
            schedule: Schedule::new(start, Period::Monthly, None).unwrap(),
            directions: empty_directions(),
        })
        .unwrap()
}

fn build_timeline_fixture(
    state: &mut ck_economy::EconomyState,
    rules: &mut ck_economy::Rules,
) -> TimelineFixtureIds {
    let mut open_kind = rules
        .contract_kinds
        .iter()
        .find(|k| k.id == "loan")
        .unwrap()
        .clone();
    open_kind.id = "open_oath".to_owned();
    open_kind.icon = None;
    open_kind.allow_open_ended = true;
    open_kind.duration_periods = None;
    rules.contract_kinds.push(open_kind);

    let (_, _, noble_id) = find_pop(state, "ailech", "noble");
    let (_, peasant_idx, peasant_id) = find_pop(state, "ailech", "peasant");
    let (_, tara_peasant_idx, lender_tara_pop) = find_pop(state, "tara", "peasant");

    let oats = Resource::Good(
        u32::try_from(rules.goods.iter().position(|g| g.id == "oats").unwrap()).unwrap(),
    );
    let nov9 = d(767, 11, 9);
    let mut c_nov = Contract {
        kind: "loan".into(),
        parties: [noble_id, peasant_id],
        start: GameTime::from_date(nov9).unwrap().hours(),
        number: 901,
        schedule: Schedule::new(nov9, Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::new(vec![BundleItem {
                resource: oats,
                value: TermItem {
                    base_millionths: 1_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            }])
            .unwrap(),
            principal: OrderedBundle::default(),
            rate_pm: 10,
            term_due_once: false,
        }],
    };
    let n901 = state.contracts.insert(c_nov.clone()).unwrap();

    // Saved Contract state collapses missed periods into arrears, so equal saved states draw identically.
    c_nov.directions[0].term.get_mut(oats).unwrap().arrears = 5;
    let n902 = state.contracts.insert(c_nov.clone()).unwrap();
    let n903 = state.contracts.insert(c_nov.clone()).unwrap();

    let mut c_carry = c_nov;
    c_carry.directions[0].term.get_mut(oats).unwrap().arrears = 0;
    let mut carry_val = TermCarry::default();
    assert_eq!(carry_val.accrue(1_000_000, 10, false), Some(0));
    c_carry.directions[0].term.get_mut(oats).unwrap().carry = carry_val;
    let n904 = state.contracts.insert(c_carry).unwrap();

    let n905 = insert_tiny_principal_contract(state, rules, lender_tara_pop, peasant_id, nov9);
    let n906 = insert_open_oath(state, [noble_id, peasant_id], d(764, 5, 1));
    let n907 = insert_open_oath(state, [noble_id, peasant_id], d(767, 5, 1));

    TimelineFixtureIds {
        peasant_idx,
        tara_peasant_idx,
        n901,
        n902,
        n903,
        n904,
        n905,
        n906,
        n907,
    }
}

const TIMELINE_CHECK_LUA: &str = r#"
local docs = require("lib.contract_document")
local win = require("lib.contracts_window")
local theme = require("lib.theme")

local p_dec = window.actual_place("ailech", 1).pops[__PEASANT_IDX__ + 1]
local p_jan = window.actual_place("ailech", 2).pops[__PEASANT_IDX__ + 1]
local p_rel = window.actual_place("ailech", 3).pops[__PEASANT_IDX__ + 1]
local function by_num(pop, n)
  for _, c in ipairs(pop.contracts) do if c.number == n then return c end end
end

local function inspect_doc(c)
  forget_drawn()
  local d = docs.open{contract = c, revision = 1, world = 0}
  local rects = {}
  for _, r in ipairs(drawn_rects) do rects[#rects + 1] = r end
  local texts = {}
  for _, t in ipairs(drawn_texts) do texts[#texts + 1] = t.text end
  d:close()
  local has_green, has_red = false, false
  for _, r in ipairs(rects) do
    if r.colour == theme.colour("ink_green") then has_green = r.width end
    if r.colour == theme.colour("ink_red") then has_red = true end
  end
  return table.concat(texts, "\n"), rects, has_green, has_red
end

local t_dec, _, g_dec = inspect_doc(by_num(p_dec, __N901__))
assert(not g_dec and t_dec:find("elapsed 0 of 12 months", 1, true), "Dec 10 elapsed=0: " .. t_dec)
local t_jan, _, g_jan = inspect_doc(by_num(p_jan, __N901__))
assert(g_jan and g_jan > 0 and t_jan:find("elapsed 1 of 12 months", 1, true), "Jan 1 elapsed=1: " .. t_jan)

local _, rects_a = inspect_doc(by_num(p_jan, __N902__))
local _, rects_b = inspect_doc(by_num(p_jan, __N903__))
assert(#rects_a == #rects_b, "identical timeline draw count")

local t_carry, _, g_carry, r_carry = inspect_doc(by_num(p_jan, __N904__))
assert(g_carry and not r_carry, "carry-rounded month draws green with no red mark")

local t_tiny_before = inspect_doc(by_num(p_jan, __N905__))
assert(t_tiny_before:find("the loan: <0.01 cows", 1, true), "shows <0.01 cows: " .. t_tiny_before)
assert(not t_tiny_before:find("at the start", 1, true), "successor has no initial bundle")
assert(t_tiny_before:find("Tara", 1, true), "before move shows Tara: " .. t_tiny_before)
local t_tiny_after = inspect_doc(by_num(p_rel, __N905__))
assert(t_tiny_after:find("Cashel", 1, true), "after move+reload shows Cashel: " .. t_tiny_after)

local t_rel = inspect_doc(by_num(p_rel, __N901__))
assert(t_rel == t_jan, "same view after save and reload")

local t_open, _, g_open = inspect_doc(by_num(p_jan, __N906__))
assert(not g_open and t_open:find("since 1 May 764, no fixed end", 1, true) and t_open:find("elapsed ", 1, true),
  "open-ended non-debt doc: " .. t_open)

local function tile_order(win_obj)
  local order = {}
  for _, item in ipairs(win_obj.stack.items) do
    for _, hit in ipairs(item.hits or {}) do
      local num = hit.part ~= nil and hit.part:match("^tile_(%d+)$")
      if num ~= nil then order[#order + 1] = tonumber(num) end
    end
  end
  return order
end

local w = win.open{pop = p_rel, place = "ailech", slot = __PEASANT_IDX__, revision = 3, world = 0}
w.bar:choose(3)
local sorted = tile_order(w)
assert(#sorted == #p_rel.contracts and sorted[#sorted - 1] == __N906__ and sorted[#sorted] == __N907__,
  "contracts_window term_done sort puts open-ended after fixed-term, oldest start first")
w:close()
note("timeline_and_tiny_ok")
"#;

#[test]
fn schedule_timeline_carries_tiny_principal_and_moved_lender_follow_contracts_spec() {
    let (mut state, mut rules) = shipped_economy_and_rules();
    let ids = build_timeline_fixture(&mut state, &mut rules);
    let mut moved = ck_economy::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    let tara_idx = moved.places.iter().position(|p| p.id == "tara").unwrap();
    let cashel_idx = moved.places.iter().position(|p| p.id == "cashel").unwrap();
    let moved_pop = moved.places[tara_idx].pops.remove(ids.tara_peasant_idx);
    moved.places[cashel_idx].pops.push(moved_pop);

    let place_ids = vec!["ailech".to_owned(), "tara".to_owned(), "cashel".to_owned()];
    let actual_place = actual_place_fn(
        &rules,
        &[
            (1, &state, d(767, 12, 10)),
            (2, &state, d(768, 1, 1)),
            (3, &moved, d(768, 1, 1)),
        ],
        &place_ids,
    );

    let check = TIMELINE_CHECK_LUA
        .replace("__PEASANT_IDX__", &ids.peasant_idx.to_string())
        .replace("__N901__", &ids.n901.to_string())
        .replace("__N902__", &ids.n902.to_string())
        .replace("__N903__", &ids.n903.to_string())
        .replace("__N904__", &ids.n904.to_string())
        .replace("__N905__", &ids.n905.to_string())
        .replace("__N906__", &ids.n906.to_string())
        .replace("__N907__", &ids.n907.to_string());

    let script = script_with_prelude(
        &custom_prelude(
            "place_data[#place_data + 1] = {id = 'tara', name = 'Tara', kind = 'town', size = 2}\nplace_data[#place_data + 1] = {id = 'cashel', name = 'Cashel', kind = 'town', size = 2}",
        ),
        &[&format!("ctime(1, 1, 0)\n{check}")],
    );
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.opened();
    assert!(notes(&rig).iter().any(|l| l == "timeline_and_tiny_ok"));
}

const THREE_PRELUDE_LUA: &str = r#"
local three = {}
for i = 1, 3 do
  local is_loan = (i == 2)
  three[i] = {
    number = i, kind = is_loan and "loan" or "base_clientship", icon = is_loan and "sack" or "cow_head",
    culture = is_loan and false or "gaelic", pop_side = is_loan and 1 or 0,
    parties = {
      {pop_id = "0000000000000001", side = is_loan and "lender" or "lord", pop_kind = "noble", place = "ailech", credit_pm = 700, protection_pm = false, forced_end = false},
      {pop_id = "0000000000000002", side = is_loan and "borrower" or "client", pop_kind = "peasant", place = "ailech", credit_pm = 500, protection_pm = false, forced_end = false},
    },
    made = {year = 765, month = 3, day = 1}, end_date = {year = 772, month = 3, day = 1},
    period_kind = "monthly", period_days = false, duration_periods = 84, elapsed_periods = i, periods_paid = i,
    open_ended = false, in_arrears = false, winter_hospitality = false, winter_hospitality_days = false, harvest_labour = false, harvest_labour_days = false, debt = false,
    directions = {},
  }
end
VIEWS[1].ailech.pops[2].contracts = three
VIEWS[1].ailech.pops[2].security = {value_pm = 700, wanted_pm = 700, base_pm = 500, modifiers = {}}
VIEWS[1].ailech.pops[2].credit = {value_pm = 500, minimums = {}}
"#;

const THREE_STEP_LUA: &str = r#"
local has_dots = false
for _, t in ipairs(drawn_texts) do if t.text == "…" then has_dots = true end end
assert(not has_dots, "3 contracts row has no ellipsis")
local icon_hits = 0
for _, item in ipairs(screen_stack.items) do
  for _, hit in ipairs(item.hits or {}) do
    if hit.part ~= nil and hit.part:match("^contract_%d+$") then icon_hits = icon_hits + 1 end
  end
end
assert(icon_hits == 3, "3 contracts show all 3 icons: " .. icon_hits)
note("three_contracts_ok")
"#;

const STACK_PRELUDE_LUA: &str = r#"
place_data[#place_data + 1] = {id = "long_place", name = "Cnoc Graffann of the Very Long Plain", kind = "town", size = 3}
local function mk(n, is_loan, arrears)
  return {
    number = n,
    kind = is_loan and "loan" or "base_clientship",
    icon = is_loan and "sack" or "cow_head",
    culture = is_loan and false or "gaelic",
    pop_side = (is_loan or n == 3) and 1 or 0,
    parties = {
      {pop_id = "0000000000000001", side = is_loan and "lender" or "lord", pop_kind = "noble", place = "ailech", credit_pm = 700, protection_pm = false, forced_end = false},
      {pop_id = "0000000000000002", side = is_loan and "borrower" or "client", pop_kind = "peasant", place = "long_place", credit_pm = 500, protection_pm = false, forced_end = false},
    },
    made = {year = 765, month = 3, day = 1},
    end_date = {year = 772, month = 3, day = 1},
    period_kind = "monthly",
    period_days = false,
    duration_periods = 84,
    elapsed_periods = n * 2,
    periods_paid = n * 2,
    open_ended = false,
    in_arrears = arrears,
    winter_hospitality = false,
    winter_hospitality_days = false,
    harvest_labour = false,
    harvest_labour_days = false,
    debt = false,
    directions = {{payer = 1, given_text = "0.00", initial = {}, final_payment = {}, term = {},
      arrears = arrears and {{resource_kind = "good", id = "oats", unit = "bushel", amount_text = "3", exact_one = false, fractional = false}} or {},
      principal = {}, rate_pm = 10, term_due_once = true}},
  }
end
local twentyfour = {}
for i = 1, 24 do twentyfour[i] = mk(i, i % 2 == 0, i == 2) end
VIEWS[1].ailech.pops[2].contracts = twentyfour
VIEWS[1].ailech.pops[2].security = {value_pm = 700, wanted_pm = 700, base_pm = 500, modifiers = {}}
VIEWS[1].ailech.pops[2].credit = {value_pm = 500, minimums = {}}
"#;

const STACK_AFTER_OPEN_LUA: &str = r#"
local theme = require("lib.theme")
local has_dots, has_red_dot = false, false
for _, t in ipairs(drawn_texts) do if t.text == "…" then has_dots = true end end
for _, r in ipairs(drawn_rects) do if r.colour == theme.colour("ink_red") and r.width == 2 and r.height == 2 then has_red_dot = true end end
assert(has_dots, "24 contracts row shows …")
assert(has_red_dot, "contract in arrears shows red dot")

local contracts_item, first_hit, arrow_hit
for _, item in ipairs(screen_stack.items) do
  for _, hit in ipairs(item.hits or {}) do
    if hit.part == "contract_1" then contracts_item = item; first_hit = hit end
    if hit.part == "contracts_arrow" then contracts_item = item; arrow_hit = hit end
  end
end
assert(contracts_item ~= nil and first_hit ~= nil and arrow_hit ~= nil)
local ox, oy = screen_stack.origin_x + screen_stack.x, screen_stack.origin_y + screen_stack.y
local item_y
for idx, it in ipairs(screen_stack.items) do if it == contracts_item then item_y = screen_stack.tops[idx]; break end end
note(string.format("icon1_pt %g %g", ox + (first_hit.x + first_hit.width / 2) * 2, oy + item_y + (first_hit.y + first_hit.height / 2) * 2))
note(string.format("arrow_pt %g %g", ox + (arrow_hit.x + arrow_hit.width / 2) * 2, oy + item_y + (arrow_hit.y + arrow_hit.height / 2) * 2))
"#;

const STACK_STEP_DOC1_LUA: &str = r#"
local docs = require("lib.contract_document")
assert(docs.open_count() == 1 and docs.is_open(1), "icon click opened contract 1")
local doc1 = docs.documents()[1]
note(string.format("doc1_body_pt %g %g", doc1.x + 20, doc1.y + 80))
note(string.format("doc1_close_pt %g %g", doc1.close_button.x + doc1.x + doc1.close_button.width / 2, doc1.close_button.y + doc1.y + doc1.close_button.height / 2))
"#;

const STACK_STEP_WINDOW_LUA: &str = r#"
local cwin = require("lib.contracts_window")
local docs = require("lib.contract_document")
local cur = cwin.current()
assert(cur ~= nil, "arrow opened contracts window")
assert(#cur.contracts == 24 and cur.window.title:find("24 contracts", 1, true))
local saw_clipped = false
for _, t in ipairs(drawn_texts) do
  if t.text:find("Cnoc ", 1, true) and t.text ~= "Cnoc Graffann of the Very Long Plain" and font.layout(t.text, t.font).width <= (68 - 8) then
    saw_clipped = true
  end
end
assert(saw_clipped, "long place names are clipped to tile width")
local function tile_order(win_obj)
  local order = {}
  for _, item in ipairs(win_obj.stack.items) do
    for _, hit in ipairs(item.hits or {}) do
      local num = hit.part ~= nil and hit.part:match("^tile_(%d+)$")
      if num ~= nil then order[#order + 1] = tonumber(num) end
    end
  end
  return order
end

cur.bar:choose(1) -- kind (ascending: "base clientship" < "loan")
local by_kind = tile_order(cur)
assert(#by_kind == 24)
for idx = 1, 12 do assert(by_kind[idx] % 2 == 1, "kind sort places base clientship before loan") end
for idx = 13, 24 do assert(by_kind[idx] % 2 == 0, "kind sort groups loan after base clientship") end

cur.bar:choose(2) -- other_side (ascending: "client ..." < "lender ..." < "lord ...")
local by_other = tile_order(cur)
assert(#by_other == 24)
for idx = 1, 11 do assert(by_other[idx] % 2 == 1 and by_other[idx] ~= 3, "other_side sort places client first") end
for idx = 12, 23 do assert(by_other[idx] % 2 == 0, "other_side sort places lender second") end
assert(by_other[24] == 3, "other_side sort places lord last")

cur.bar:choose(3) -- term_done (descending: elapsed = n * 2 -> 24 down to 1)
local by_term = tile_order(cur)
assert(#by_term == 24)
for idx = 1, 24 do assert(by_term[idx] == 25 - idx, "term_done sort descends by completion") end

cur.bar:choose(4) -- arrears (descending: contract 2 is in arrears)
local by_arrears = tile_order(cur)
assert(#by_arrears == 24 and by_arrears[1] == 2, "arrears sort places contract 2 first")
cur.bar:toggle(2, "borrower")
assert(cur.bar.shown == 12, "borrower filter finds the 12 loan contracts: " .. tostring(cur.bar.shown))
cur.bar:clear()
cur.bar:toggle(1, "loan")
assert(cur.bar.shown == 12, "loan filter finds 12 contracts")
cur.bar:clear()
cur.bar:toggle(3, "in_arrears")
assert(cur.bar.shown == 1, "arrears filter finds the 1 overdue contract")
cur.bar:clear()
cur.bar:choose(nil)
assert(cur.bar.shown == 24)
local sx, sy = cur.stack.origin_x + cur.stack.x, cur.stack.origin_y + cur.stack.y
local t2_x, t2_y
for idx, it in ipairs(cur.stack.items) do
  for _, hit in ipairs(it.hits or {}) do
    if hit.part == "tile_2" then
      t2_x = sx + (hit.x + hit.width / 2) * 2
      t2_y = sy + cur.stack.tops[idx] + (hit.y + hit.height / 2) * 2
    end
  end
end
assert(t2_x ~= nil, "tile_2 hit present")
note(string.format("tile2_pt %g %g", t2_x, t2_y))
assert(docs.open_count() == 1, "doc A still open")
"#;

const STACK_STEP_BOTH_LUA: &str = r#"
local docs = require("lib.contract_document")
assert(docs.open_count() == 2, "both A and B open")
assert(docs.documents()[2].contract.number == 2, "B is on top")
local doc1 = docs.documents()[1]
note(string.format("doc1_top_left_pt %g %g", doc1.x + doc1.outer_w - 20, doc1.y + 100))
"#;

const STACK_STEP_RAISE_LUA: &str = r#"
local docs = require("lib.contract_document")
assert(docs.open_count() == 2, "click A body raised A, left both open")
assert(docs.documents()[2].contract.number == 1, "A is now on top")
local doc1 = docs.documents()[2]
note(string.format("doc1_close_now_pt %g %g", doc1.x + doc1.close_button.x + doc1.close_button.width / 2, doc1.y + doc1.close_button.y + doc1.close_button.height / 2))
"#;

const STACK_STEP_CLOSED_LUA: &str = r#"
local docs = require("lib.contract_document")
assert(docs.open_count() == 1 and docs.documents()[1].contract.number == 2, "closing A left B open")
"#;

const STACK_STEP_REOPEN_LUA: &str = r#"
local docs = require("lib.contract_document")
assert(docs.open_count() == 1 and docs.documents()[1].contract.number == 2, "clicking B tile again raises B without opening duplicate")
note("stack_and_window_ok")
"#;

#[test]
fn icon_row_contracts_window_sorts_filters_and_document_stack_clicks_work_end_to_end() {
    let three_prelude = custom_prelude(THREE_PRELUDE_LUA);
    let mut rig3 = rig_with_prelude_at(
        &three_prelude,
        &steps_after_open(&[THREE_STEP_LUA]),
        1800,
        900,
        2,
    );
    open_pop(&mut rig3, 1);
    assert!(notes(&rig3).iter().any(|l| l == "three_contracts_ok"));

    let stack_prelude = custom_prelude(STACK_PRELUDE_LUA);
    let mut rig = rig_with_prelude_at(
        &stack_prelude,
        &steps_after_open(&[
            STACK_AFTER_OPEN_LUA,
            STACK_STEP_DOC1_LUA,
            STACK_STEP_WINDOW_LUA,
            STACK_STEP_BOTH_LUA,
            STACK_STEP_RAISE_LUA,
            STACK_STEP_CLOSED_LUA,
            STACK_STEP_REOPEN_LUA,
        ]),
        1800,
        900,
        2,
    );

    open_pop(&mut rig, 1);
    let (ix, iy) = point_of(&rig, "icon1_pt ");
    let (ax, ay) = point_of(&rig, "arrow_pt ");
    click(&mut rig, ix, iy);
    rig.opened();
    click(&mut rig, ax, ay);
    rig.opened();
    let (tx, ty) = point_of(&rig, "tile2_pt ");
    click(&mut rig, tx, ty);
    rig.opened();
    let (bx, by) = point_of(&rig, "doc1_top_left_pt ");
    click(&mut rig, bx, by);
    rig.opened();
    let (cx, cy) = point_of(&rig, "doc1_close_now_pt ");
    click(&mut rig, cx, cy);
    rig.opened();
    click(&mut rig, tx, ty);
    rig.opened();
    assert!(notes(&rig).iter().any(|l| l == "stack_and_window_ok"));
}

/// The place comes from the production `game.place`, so the ids are the host's own; both are beyond `i64::MAX`.
#[test]
fn an_open_contracts_window_keeps_its_own_pop_across_an_economy_revision() {
    let (state, rules) = shipped_economy_and_rules();
    let beyond = |pop: &ck_economy::PopState| i64::try_from(pop.id).is_err();
    let (place, first, second) = state
        .places
        .iter()
        .find_map(|place| {
            let first = place.pops.iter().position(beyond)?;
            let second = place
                .pops
                .iter()
                .position(|pop| beyond(pop) && pop.kind != place.pops[first].kind)?;
            Some((place, first, second))
        })
        .expect("a shipped place with two such pops");
    let place_ids: Vec<String> = state.places.iter().map(|p| p.id.clone()).collect();
    let date = d(768, 1, 1);
    let actual_place = actual_place_fn(&rules, &[(1, &state, date), (2, &state, date)], &place_ids);
    let open = format!(
        r#"ctime(1, 1, 0)
local windows, pops = require("lib.contracts_window"), window.actual_place("{0}", 1).pops
windows.open{{pop = pops[{second} + 1], place = "{0}", slot = {second}, revision = 1, world = 0}}
note("contracts_of " .. windows.current().pop_kind .. " @" .. windows.current().revision)"#,
        place.id
    );
    let next = r#"ctime(2, 2, 0)
local shown = require("lib.contracts_window").current()
note("contracts_of " .. shown.pop_kind .. " @" .. shown.revision)"#;
    let script = script_with_prelude(&custom_prelude(""), &[&open, next]);
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.opened();
    rig.opened();
    let shown: Vec<String> = notes(&rig)
        .into_iter()
        .filter(|line| line.starts_with("contracts_of "))
        .collect();
    let kind = &place.pops[second].kind;
    assert_eq!(
        shown,
        [
            format!("contracts_of {kind} @1"),
            format!("contracts_of {kind} @2"),
        ],
        "{} (first {}, second {})",
        place.id,
        place.pops[first].kind,
        kind
    );
}
