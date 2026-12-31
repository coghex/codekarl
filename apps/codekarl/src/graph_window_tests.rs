//! CK-441 (history slice B): the graph windows, their chart layout and the requests they make, in the UI rig and without a window.
//!
//! Each case is a Lua script run against the real UI libraries with the three history calls (`game.history_subjects`, `game.history_graph`,
//! `game.history_take`) replaced by fixtures the script owns, so every answer arrives exactly when the case delivers it: nothing sleeps.
//! A script asserts in Lua and records `ok` or the error; the case reads the records.

use crate::readout_tests::Readout;

/// What every script starts with: the libraries, three places and two same-type pops at one of them, and the fixture host.
const PRELUDE: &str = r"
local windows = require('lib.window')
windows.update_viewport(1280, 800)
local graph = require('lib.graph_window')
local chart = require('lib.graph_chart')
local P = require('lib.ui').P
local view = {width = 1280, height = 800}
graph.init{view = view}
local requests, pending = {}, {}
game.places = function() return {{id = 'cong', name = 'Cong'}, {id = 'armagh', name = 'Armagh'}} end
game.history_subjects = function()
  return {revision = 1, tags = {'global'}, places = {global = {'cong', 'armagh'}}, goods = {'oats'}, pops = {
    cong = {
      {id = '0000000000000001', kind = 'peasant', culture = 'irish', religion = 'pagan', adds = 'religion', ordinal = 0},
      {id = '0000000000000002', kind = 'peasant', culture = 'irish', religion = 'christian', adds = 'religion', ordinal = 0},
    },
    armagh = {
      {id = '0000000000000003', kind = 'clergy', culture = 'irish', religion = 'christian', adds = 'both', ordinal = 2},
    },
  }}
end
game.history_graph = function(request) requests[#requests + 1] = request end
game.history_take = function() local out = pending; pending = {}; return out end
local function columns(count, values)
  local result = {}
  for index = 1, count do
    result[index] = {from = {year = 770, month = 1}, to = {year = 770, month = 1}, months = 1, record = true, values = values}
  end
  return result
end
local function answer(request, revision, budget, count)
  return {request = request.request, revision = revision, budget = budget, step = 'month', horizon = {year = 770, month = 12},
    stacked = true, rate = false, series = {'workers', 'dependents'}, columns = columns(count or 3, {4.0, 2.0})}
end
local function run(body)
  local ok, err = pcall(body)
  window.record(ok and 'ok' or ('error ' .. tostring(err)))
end
";

fn run(body: &str) -> Vec<String> {
    let readout = Readout::script(&format!("{PRELUDE}\n{body}"));
    readout
        .entries()
        .iter()
        .filter_map(|entry| entry.strip_prefix("record ").map(str::to_owned))
        .filter(|record| record != "mark")
        .collect()
}

fn ok(body: &str) {
    let records = run(body);
    assert_eq!(records, ["ok"], "{records:?}");
}

mod chart_and_export;
mod layout_and_refresh;
