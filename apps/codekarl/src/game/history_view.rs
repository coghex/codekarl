//! What the graph viewer reads of the recorded history (history slice B, CK-441).
//!
//! The recorder ([`super::history`]) lives in the simulation owner. After every change to its history (a month recorded, a load) the
//! owner publishes an immutable [`View`] to a [`Host`] shared with the UI link. The UI asks the host for the subjects it can graph
//! ([`Host::subjects`]) and for graphs ([`Host::request`]); a graph is computed on a thread of its own from the year files, the
//! years held in memory and the running year, and its answer waits in a queue the UI takes from ([`Host::take`]). Nothing here
//! reads or changes simulation state, and nothing runs on the simulation thread.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::history::MonthRecord;

mod host;
mod query;
mod serialize;
#[cfg(test)]
mod tests;

pub(crate) use self::host::Host;
pub(super) use self::query::{food_year, graph};
pub(super) use self::serialize::{Labelled, subjects};
#[cfg(test)]
use self::serialize::{label_pops, number_ties};

/// Outcome of writing a chart CSV via [`Host::export`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExportOutcome {
    pub(crate) filename: String,
    pub(crate) unchanged: bool,
}
/// The `global` subject's name.
pub(crate) const GLOBAL: &str = "global";
/// A chart has at most this many columns (rule 35).
pub(crate) const MAX_COLUMNS: u32 = 250;
/// A stacked chart names this many series by good before the rest are `other` (rule 32).
const NAMED_GOODS: usize = 6;

static REVISIONS: AtomicU64 = AtomicU64::new(1);

/// A history revision no earlier one has had: the host advances it whenever the running history changes (rule 42).
pub(crate) fn next_revision() -> u64 {
    REVISIONS.fetch_add(1, Ordering::Relaxed)
}

/// The running history at one revision, immutable.
pub(super) struct View {
    pub(super) revision: u64,
    pub(super) saves: PathBuf,
    pub(super) campaign: u64,
    /// The history's first month (rule 10).
    pub(super) origin: (u16, u8),
    /// The scenario's start date.
    pub(super) start: ck_map::ScenarioStart,
    /// The finished years, by year and file hash.
    pub(super) years: Vec<(u16, [u8; 32])>,
    /// Years whose file may not be on disk yet: their bytes by hash.
    pub(super) pending: Vec<([u8; 32], Arc<Vec<u8>>)>,
    /// The unfinished year's months.
    pub(super) running: Arc<Vec<MonthRecord>>,
    /// The last month the history should hold (rule 34); `None` before the first record is due.
    pub(super) horizon: Option<(u16, u8)>,
}

/// What a graph window says until the history's first month is recorded (CK-651).
const NO_MONTH_YET: &str = "no records until the first month ends";

impl View {
    /// The index of the last month the history should hold, or `None` before its first month is recorded.
    fn last_month(&self) -> Option<i64> {
        let (year, month) = self.horizon?;
        let last = index_of(year, month);
        (last >= index_of(self.origin.0, self.origin.1)).then_some(last)
    }

    /// The days of the history's first month that were played, and the days in it; one of one when it is not the month the scenario
    /// starts in.
    fn first_month_days(&self) -> (u128, u128) {
        let start = self.start;
        match ck_sim::days_in_month(start.year, start.month) {
            Ok(length) if self.origin == (start.year, start.month) => {
                (u128::from(length + 1 - start.day), u128::from(length))
            }
            _ => (1, 1),
        }
    }
}

/// The last month the running history should hold when the clock stands at `date` (the hour that runs next): the month before the
/// current one once its 1st has been recorded, otherwise the one before that.
pub(crate) fn horizon_at(date: ck_sim::Date) -> Option<(u16, u8)> {
    let recorded = date.day > 1 || date.hour > super::core::ECONOMY_HOUR;
    let back = if recorded { 1 } else { 2 };
    let index = index_of(date.year, date.month) - back;
    (index >= index_of(1, 1)).then(|| of_index(index))
}

fn index_of(year: u16, month: u8) -> i64 {
    i64::from(year) * 12 + i64::from(month) - 1
}

fn of_index(index: i64) -> (u16, u8) {
    (
        u16::try_from(index.div_euclid(12)).unwrap_or(0),
        u8::try_from(index.rem_euclid(12) + 1).unwrap_or(1),
    )
}

/// How a window's range is chosen (rule 34).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Range {
    Year,
    Years3,
    Years10,
    All,
}

impl Range {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "1y" => Self::Year,
            "3y" => Self::Years3,
            "10y" => Self::Years10,
            "all" => Self::All,
            _ => return None,
        })
    }
}

/// The span of one column (rule 35), smallest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Month,
    Season,
    Year,
    Decade,
    Quarter,
    Century,
}

impl Step {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Month => "month",
            Self::Season => "season",
            Self::Year => "year",
            Self::Decade => "decade",
            Self::Quarter => "quarter century",
            Self::Century => "century",
        }
    }

    fn larger(self) -> Option<Self> {
        Some(match self {
            Self::Month => Self::Season,
            Self::Season => Self::Year,
            Self::Year => Self::Decade,
            Self::Decade => Self::Quarter,
            Self::Quarter => Self::Century,
            Self::Century => return None,
        })
    }

    /// The column a month falls in. Seasons run December to February, March to May, June to August and September to November;
    /// decades, quarter centuries and centuries start at years divisible by 10, 25 and 100.
    fn bucket(self, month: i64) -> i64 {
        let year = month.div_euclid(12);
        match self {
            Self::Month => month,
            Self::Season => (month + 1).div_euclid(3),
            Self::Year => year,
            Self::Decade => year.div_euclid(10),
            Self::Quarter => year.div_euclid(25),
            Self::Century => year.div_euclid(100),
        }
    }

    /// The first and last month a column holds.
    fn span(self, bucket: i64) -> (i64, i64) {
        match self {
            Self::Month => (bucket, bucket),
            Self::Season => (bucket * 3 - 1, bucket * 3 + 1),
            Self::Year => (bucket * 12, bucket * 12 + 11),
            Self::Decade => (bucket * 120, bucket * 120 + 119),
            Self::Quarter => (bucket * 300, bucket * 300 + 299),
            Self::Century => (bucket * 1200, bucket * 1200 + 1199),
        }
    }
}

/// What a window shows the history of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    Global,
    Tag(String),
    Place(String),
    Pop(u64),
}

/// A graph of a subject (rule 32).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Graph {
    People,
    BirthsDeaths,
    FoodYear,
    Price(String),
    Made,
    Used,
}

impl Graph {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "people" => Self::People,
            "births_deaths" => Self::BirthsDeaths,
            "food_year" => Self::FoodYear,
            "made" => Self::Made,
            "used" => Self::Used,
            other => Self::Price(other.strip_prefix("price:")?.to_owned()),
        })
    }

    fn stacked(&self) -> bool {
        matches!(self, Self::People | Self::Made | Self::Used)
    }

    fn rate(&self) -> bool {
        matches!(self, Self::BirthsDeaths)
    }
}

/// One request for a graph (rule 42).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub(crate) subject: Subject,
    pub(crate) graph: Graph,
    pub(crate) range: Range,
    /// The plot's column budget (rule 35).
    pub(crate) budget: u32,
    /// The window's number for this request, sent back with the answer.
    pub(crate) serial: u64,
}

/// One series' value in one column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    Number(f64),
    /// A rate whose recorded months have no people (rule 36).
    Undefined,
}

/// One column of a chart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Column {
    pub(crate) from: (u16, u8),
    pub(crate) to: (u16, u8),
    /// The months of the column that could be read; `0` is no record.
    pub(crate) months: u32,
    pub(crate) values: Vec<Value>,
    /// A rate graph's counts, one per series.
    pub(crate) counts: Vec<u64>,
    /// A rate graph's average people.
    pub(crate) people: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chart {
    pub(crate) step: Step,
    pub(crate) horizon: (u16, u8),
    pub(crate) stacked: bool,
    pub(crate) rate: bool,
    pub(crate) series: Vec<String>,
    pub(crate) columns: Vec<Column>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Outcome {
    /// The horizon is before the history's first month (rule 34).
    NoRecords,
    /// Even centuries outnumber the plot's pixels (rule 35).
    TooNarrow,
    Chart(Chart),
}

/// The answer to one request.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Answer {
    pub(crate) request: u64,
    pub(crate) revision: u64,
    pub(crate) budget: u32,
    pub(crate) outcome: Outcome,
    /// For a pop's graph, the pop's own latest record in the whole history read, whatever range is plotted (its type, culture, religion and
    /// place), with what its label adds to its type and its number as the picker would give them at that record's month, so a window can
    /// name it exactly when the latest month's subjects do not list it (rules 23, 23a).
    pub(super) pop: Option<Labelled>,
}

/// Decoded year files by hash. Files never change, so an entry is right for as long as it is kept; a load drops them all.
#[derive(Default)]
pub(crate) struct Cache {
    years: HashMap<[u8; 32], Arc<Vec<MonthRecord>>>,
}

impl Cache {
    #[cfg(test)]
    fn len(&self) -> usize {
        self.years.len()
    }
}
