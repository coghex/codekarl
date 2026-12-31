use super::characters::CHARACTERS;
use super::*;

// ---------------------------------------------------------------------------------------------
// The market's list bar (CK-296, slice L3)
// ---------------------------------------------------------------------------------------------

/// Lua for the market tests: the lines of figures and the header (everything before the first goods row) as one text.
const MARKET_HELPERS: &str = r#"
function figures()
  local texts = {}
  for _, item in ipairs(list_object.items) do
    if item.cells[1] ~= nil and item.cells[1].text == "good" then break end
    local cells = {}
    for _, cell in ipairs(item.cells) do cells[#cells + 1] = cell.text end
    texts[#texts + 1] = table.concat(cells, "|")
  end
  return table.concat(texts, "/")
end
-- The list item of the first goods row.
function first_goods_item()
  for _, item in ipairs(list_object.items) do
    if item.icon ~= nil then return item end
  end
end
"#;

fn shipped_panel_rig(extra: &str, steps: &[&str]) -> Rig {
    let (actual_place, _) = ledger::shipped_place_fixture();
    let prelude = format!("{PANEL_BARS}\n{MARKET_HELPERS}\n{extra}");
    let script = script_with_prelude(&prelude, steps);
    let mut rig =
        Rig::new_fixture_body_with_functions(&script, vec![("actual_place", actual_place)]);
    rig.deliver_fixture_frame_at(1800, 900, 2);
    rig
}

fn numbers_of(line: &str) -> Vec<i64> {
    line.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter(|part| !part.is_empty() && *part != "-")
        .map(|part| part.parse().unwrap())
        .collect()
}

mod categories_and_tooltips;
mod filters_and_wrapping;
mod hotspots_and_graphs;
