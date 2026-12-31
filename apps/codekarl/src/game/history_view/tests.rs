//! Unit tests for history views, aggregations, file hashes, labels, and host threading.

use super::query::hex;
use super::serialize::{int, text};
use super::*;
use crate::game::history::{GoodRecord, PlaceRecord, PopRecord, encode_year};
use ck_lua::ConfigValue;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

mod files_and_labels;
mod rates_and_graphs;

fn place(id: &str, workers: u64, dependents: u64, births: u64, deaths: u64) -> PlaceRecord {
    PlaceRecord {
        id: id.into(),
        tag: None,
        people: workers + dependents,
        workers,
        dependents,
        food_year_pm: Some(10),
        births,
        deaths,
        goods: Vec::new(),
        pops: Vec::new(),
    }
}

fn month(year: u16, month: u8, places: Vec<PlaceRecord>) -> MonthRecord {
    MonthRecord {
        year,
        month,
        places,
    }
}

fn start(year: u16, month: u8, day: u8) -> ck_map::ScenarioStart {
    ck_map::ScenarioStart {
        year,
        month,
        day,
        hour: 0,
    }
}

fn view(origin: (u16, u8), horizon: Option<(u16, u8)>, running: Vec<MonthRecord>) -> View {
    View {
        revision: 7,
        saves: std::env::temp_dir().join("ck-history-view-missing"),
        campaign: 1,
        origin,
        start: start(origin.0, origin.1, 1),
        years: Vec::new(),
        pending: Vec::new(),
        running: Arc::new(running),
        horizon,
    }
}

/// A named pipe at `path`, which nobody writes to.
fn make_pipe(path: &std::path::Path) {
    use crate::boundary::supervisor::{spawn_guard, spawn_locked};
    let mut command = std::process::Command::new("/usr/bin/mkfifo");
    command.arg(path);
    let mut child = spawn_locked(&spawn_guard(), &mut command).unwrap();
    assert!(child.wait().unwrap().success());
}

fn ask(view: &View, graph: Graph, range: Range, budget: u32) -> Outcome {
    let request = Request {
        subject: Subject::Global,
        graph,
        range,
        budget,
        serial: 3,
    };
    let answer = super::graph(view, &Mutex::new(Cache::default()), &request);
    assert_eq!(
        (answer.request, answer.revision, answer.budget),
        (3, 7, budget)
    );
    answer.outcome
}

fn chart(outcome: Outcome) -> Chart {
    let Outcome::Chart(chart) = outcome else {
        panic!("expected a chart, got {outcome:?}");
    };
    chart
}
