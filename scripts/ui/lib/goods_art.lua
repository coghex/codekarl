-- Shared goods and production-method icon lookup used across location, detail, and expedition panels.
local goods_art = {}

-- This list is deliberately fixed and checked against assets/ui/goods/make_goods.py:
-- an unlisted future good keeps its readable name and falls back to goods/fallback/unknown.png.
local GOODS_WITH_ICONS = {
  "oats", "barley", "peas_beans", "vegetables", "apples", "cow_milk", "sheep_milk", "beef", "pork", "mutton",
  "fish", "seabirds", "ale", "mead", "wine", "honey", "herbs", "wool", "beeswax", "hides", "bone", "sheepskins",
  "linen", "hemp", "flax", "woollen_cloth", "leather",
  "hardwood", "peat", "cattle", "pigs", "sheep", "horses", "straw", "brushwood", "hewn_timber_hard",
  "white_fish", "oily_fish", "salmon", "freshwater_fish", "cured_fish", "eels",
  "shellfish", "seaweed", "seabird_eggs", "feathers", "sea_salt",
  "clay", "stone", "quarry_stone", "limestone", "bog_ore", "shells", "cut_stone", "lime", "charcoal",
  "wrought_iron", "iron_tools",
}
local HAS_GOODS_ICON = {}
for _, good in ipairs(GOODS_WITH_ICONS) do HAS_GOODS_ICON[good] = true end

local GOOD_ART_ALIAS = {
  salted_meat = "pork",
  tallow = "beeswax",
  soap = "beeswax",
  manure = "peat",
  night_soil = "peat",
  oatmeal = "oats",
  barley_flour = "barley",
  husks = "straw",
  hay = "straw",
  bird_game = "seabirds",
  butter = "cow_milk",
  buttermilk = "cow_milk",
  cow_cheese = "cow_milk",
  sheep_cheese = "sheep_milk",
}

local METHOD_ART_ALIAS = {
  nunnery_farming = "monastic_farming",
  hand_milling = "mixed_farming",
}

goods_art.GOODS_WITH_ICONS = GOODS_WITH_ICONS
goods_art.GOOD_ART_ALIAS = GOOD_ART_ALIAS
goods_art.METHOD_ART_ALIAS = METHOD_ART_ALIAS

function goods_art.good_path(good)
  local resolved = GOOD_ART_ALIAS[good] or good
  return HAS_GOODS_ICON[resolved] and resolved or "fallback/unknown"
end

function goods_art.good_icon(good)
  return "goods/" .. goods_art.good_path(good)
end

function goods_art.method_icon_name(id)
  return "icon_method_" .. (METHOD_ART_ALIAS[id] or id)
end

function goods_art.method_texture(id)
  return "ui/location/" .. goods_art.method_icon_name(id) .. ".png"
end

return goods_art
