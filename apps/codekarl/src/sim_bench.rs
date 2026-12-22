//! `sim-bench` (CK-647): what the running days of a new game cost, in instructions on one thread.
//!
//! It prepares a new game in a scratch directory of its own, unmeasured, and then runs the ordinary core hour by hour. Preparation and
//! hours run inside a thread pool of the size asked for. Counts of instructions and cycles, and the phases, are given for one thread only:
//! with more, the threads that wait for work spend a varying number of instructions of their own.

mod counter;
mod watch;

use std::{
    io::Write as _,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use ck_sim::Date;
use serde::Serialize;

pub(crate) use counter::{Cost, Counter};
use watch::{PARTS, Parts, Watch, part_name};

use crate::game::{
    phases::{PhaseObserver, Phases},
    saves::build_id,
    setup::bench::{Figures, Game},
};

const USAGE: &str = "sim-bench --scenario DIRECTORY --out FILE [--seed N] [--days N] [--threads N]
          [--copies N]

Measures the running days of a new game and writes one JSON file. The defaults are seed 42, 30 days and 1 thread. Build it with
--release. The file must not exist yet.

--copies says that the scenario is N separate copies of Ireland, as tools/scenario_copies.py writes them. The run then starts
only if every copy has the same 123 active places, and nothing joins two of them: no trade, recruitment, marriage, disease or way.";

const HOURS_PER_DAY: u64 = 24;

/// What the command was asked for.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Options {
    pub(crate) scenario: PathBuf,
    pub(crate) seed: u64,
    pub(crate) days: u64,
    pub(crate) threads: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) copies: Option<u32>,
    #[serde(skip)]
    pub(crate) out: PathBuf,
}

impl Options {
    fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let (mut scenario, mut out) = (None, None);
        let (mut seed, mut days, mut threads, mut copies) = (42, 30, 1, None);
        let mut arguments = arguments.into_iter();
        while let Some(option) = arguments.next() {
            let mut value = || {
                arguments
                    .next()
                    .ok_or_else(|| format!("{option} needs a value\n\n{USAGE}"))
            };
            match option.as_str() {
                "--scenario" => scenario = Some(PathBuf::from(value()?)),
                "--out" => out = Some(PathBuf::from(value()?)),
                "--seed" => {
                    seed = value()?
                        .parse()
                        .map_err(|_| "--seed must be a whole number".to_owned())?;
                }
                "--days" => days = at_least_one("--days", &value()?)?,
                "--threads" => {
                    threads = usize::try_from(at_least_one("--threads", &value()?)?)
                        .map_err(|error| format!("--threads: {error}"))?;
                }
                "--copies" => {
                    copies = Some(
                        u32::try_from(at_least_one("--copies", &value()?)?)
                            .map_err(|error| format!("--copies: {error}"))?,
                    );
                }
                _ => return Err(format!("unknown option {option}\n\n{USAGE}")),
            }
        }
        Ok(Self {
            scenario: scenario.ok_or_else(|| format!("--scenario is missing\n\n{USAGE}"))?,
            seed,
            days,
            threads,
            copies,
            out: out.ok_or_else(|| format!("--out is missing\n\n{USAGE}"))?,
        })
    }

    fn hours(&self) -> Result<u64, String> {
        self.days
            .checked_mul(HOURS_PER_DAY)
            .ok_or_else(|| "the run would end after the end of the calendar".to_owned())
    }
}

fn at_least_one(option: &str, value: &str) -> Result<u64, String> {
    value
        .parse()
        .ok()
        .filter(|number| *number >= 1)
        .ok_or_else(|| format!("{option} must be a whole number of at least 1"))
}

/// Runs the command: the text to print, or why there is no result.
pub(crate) fn command(arguments: impl IntoIterator<Item = String>) -> Result<String, String> {
    let arguments: Vec<String> = arguments.into_iter().collect();
    if arguments.iter().any(|argument| argument == "--help") {
        return Ok(USAGE.to_owned());
    }
    let options = Options::parse(arguments)?;
    run(&options, process_counter()?, |hours, scratch, phases| {
        Game::prepare(
            &options.scenario,
            options.seed,
            options.copies,
            hours,
            scratch,
            phases,
        )
    })
}

#[cfg(target_os = "macos")]
pub(crate) fn process_counter() -> Result<Arc<dyn Counter>, String> {
    let base = system_fact("hw.tbfrequency")?;
    let base = base
        .parse()
        .map_err(|_| format!("the processor's time base is not a number: {base}"))?;
    Ok(Arc::new(counter::ProcessCounter::new(base)?))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn process_counter() -> Result<Arc<dyn Counter>, String> {
    Err("the counters it reads are those of macOS".to_owned())
}

/// Measures the game that `prepare` gives for a number of hours, a scratch directory and an observer, and writes the result.
pub(crate) fn run(
    options: &Options,
    counter: Arc<dyn Counter>,
    prepare: impl FnOnce(u64, &Path, Phases) -> Result<Game, String> + Send,
) -> Result<String, String> {
    // A result that is already there is a record: it is neither replaced nor left to be taken for this run's.
    if std::fs::symlink_metadata(&options.out).is_ok() {
        return Err(format!("{} already exists", options.out.display()));
    }
    let hours = options.hours()?;
    let mut machine = Machine::read()?;
    let scratch = Scratch::new()?;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(options.threads)
        // The ordinary game is prepared on the main thread, which has this much.
        .stack_size(8 << 20)
        .build()
        .map_err(|error| format!("cannot start {} threads: {error}", options.threads))?;
    let measured = pool.install(|| measure(options, hours, counter, &scratch.0, prepare))?;
    machine.load_after = system_fact("vm.loadavg")?;
    let total = measured.total.total();
    let report = Report::new(options, machine, &measured);
    let mut text = serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?;
    text.push('\n');
    write_new(&options.out, &text)?;
    Ok(format!(
        "{}: {} hours, {}",
        options.out.display(),
        measured.total.hours(),
        if options.threads == 1 {
            format!("{} instructions", total.instructions)
        } else {
            format!("{} ns of processor time", total.cpu_ns)
        }
    ))
}

fn write_new(path: &Path, text: &str) -> Result<(), String> {
    let failed = |error| format!("cannot write {}: {error}", path.display());
    let mut file = std::fs::File::create_new(path).map_err(failed)?;
    file.write_all(text.as_bytes()).map_err(|error| {
        let _ = std::fs::remove_file(path);
        failed(error)
    })
}

/// What a finished run gives.
struct Measured {
    first: Date,
    places: usize,
    preparing_threads: usize,
    running_threads: usize,
    days: Vec<(Date, Parts)>,
    total: Parts,
    figures: Figures,
}

fn measure(
    options: &Options,
    hours: u64,
    counter: Arc<dyn Counter>,
    scratch: &Path,
    prepare: impl FnOnce(u64, &Path, Phases) -> Result<Game, String>,
) -> Result<Measured, String> {
    let watch = Arc::new(Watch::new(counter));
    let phases = (options.threads == 1).then(|| Arc::clone(&watch) as Arc<dyn PhaseObserver>);
    let preparing_threads = rayon::current_num_threads();
    let mut game = prepare(hours, scratch, phases)?;
    let first = game.date()?;
    let places = game.active_places();
    let running_threads = rayon::current_num_threads();
    let mut days = Vec::new();
    let mut total = Parts::default();
    for _ in 0..options.days {
        let date = game.date()?;
        for _ in 0..HOURS_PER_DAY {
            let read = watch.hour(|| game.run_hour());
            game.check()?;
            read?;
        }
        let day = watch.take();
        total.add(&day);
        days.push((date, day));
    }
    Ok(Measured {
        first,
        places,
        preparing_threads,
        running_threads,
        days,
        total,
        figures: game.figures()?,
    })
}

/// A directory of this run's own, removed with everything in it.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "codekarl-sim-bench-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path)
            .map_err(|error| format!("cannot create {}: {error}", path.display()))?;
        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One value the operating system gives by name.
fn system_fact(name: &str) -> Result<String, String> {
    let output = Command::new("/usr/sbin/sysctl")
        .args(["-n", name])
        .output()
        .map_err(|error| format!("cannot read {name}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cannot read {name}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The machine, and how busy it was: the average number of running threads over 1, 5 and 15 minutes.
#[derive(Serialize)]
struct Machine {
    model: String,
    processor: String,
    cores: String,
    memory_bytes: String,
    macos: String,
    load_before: String,
    load_after: String,
}

impl Machine {
    fn read() -> Result<Self, String> {
        Ok(Self {
            model: system_fact("hw.model")?,
            processor: system_fact("machdep.cpu.brand_string")?,
            cores: system_fact("hw.ncpu")?,
            memory_bytes: system_fact("hw.memsize")?,
            macos: system_fact("kern.osproductversion")?,
            load_before: system_fact("vm.loadavg")?,
            load_after: String::new(),
        })
    }
}

/// A cost as the result shows it: instructions and cycles for one thread only.
#[derive(Serialize)]
struct Shown {
    #[serde(skip_serializing_if = "Option::is_none")]
    instructions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cycles: Option<u64>,
    cpu_ns: u64,
    wall_ns: u64,
}

impl Shown {
    fn new(cost: Cost, one_thread: bool) -> Self {
        Self {
            instructions: one_thread.then_some(cost.instructions),
            cycles: one_thread.then_some(cost.cycles),
            cpu_ns: cost.cpu_ns,
            wall_ns: cost.wall_ns,
        }
    }
}

#[derive(Serialize)]
struct Report<'a> {
    source_version: String,
    build_profile: &'static str,
    options: &'a Options,
    machine: Machine,
    /// The pool's threads, as the preparation and the hours found them.
    preparing_threads: usize,
    running_threads: usize,
    start: String,
    active_places: usize,
    ticks: u64,
    total: Shown,
    /// The total over the active places and the days.
    per_place_per_day: Shown,
    days: Vec<DayReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phases: Option<Vec<PhaseReport>>,
    first_of_month_days: FirstDays,
    figures: &'a Figures,
}

#[derive(Serialize)]
struct DayReport {
    date: String,
    #[serde(flatten)]
    cost: Shown,
}

#[derive(Serialize)]
struct PhaseReport {
    name: &'static str,
    calls: u64,
    #[serde(flatten)]
    cost: Shown,
}

#[derive(Serialize)]
struct FirstDays {
    days: usize,
    total: Shown,
    #[serde(skip_serializing_if = "Option::is_none")]
    phases: Option<Vec<PhaseReport>>,
}

fn day_name(date: Date) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

fn phase_reports(parts: &Parts) -> Vec<PhaseReport> {
    (0..PARTS)
        .map(|part| PhaseReport {
            name: part_name(part),
            calls: parts.calls[part],
            cost: Shown::new(parts.cost[part], true),
        })
        .collect()
}

impl<'a> Report<'a> {
    fn new(options: &'a Options, machine: Machine, measured: &'a Measured) -> Self {
        let one = options.threads == 1;
        let total = measured.total.total();
        let place_days = u64::try_from(measured.places)
            .unwrap_or(u64::MAX)
            .saturating_mul(options.days)
            .max(1);
        let mut first_days = Parts::default();
        let mut first_count = 0;
        for (_, day) in measured.days.iter().filter(|(date, _)| date.day == 1) {
            first_days.add(day);
            first_count += 1;
        }
        Self {
            source_version: build_id(),
            build_profile: env!("CK_BUILD_PROFILE"),
            options,
            machine,
            preparing_threads: measured.preparing_threads,
            running_threads: measured.running_threads,
            start: format!("{} {:02}:00", day_name(measured.first), measured.first.hour),
            active_places: measured.places,
            ticks: measured.total.hours(),
            total: Shown::new(total, one),
            per_place_per_day: Shown::new(
                Cost {
                    instructions: total.instructions / place_days,
                    cycles: total.cycles / place_days,
                    cpu_ns: total.cpu_ns / place_days,
                    wall_ns: total.wall_ns / place_days,
                },
                one,
            ),
            days: measured
                .days
                .iter()
                .map(|(date, day)| DayReport {
                    date: day_name(*date),
                    cost: Shown::new(day.total(), one),
                })
                .collect(),
            phases: one.then(|| phase_reports(&measured.total)),
            first_of_month_days: FirstDays {
                days: first_count,
                total: Shown::new(first_days.total(), one),
                phases: one.then(|| phase_reports(&first_days)),
            },
            figures: &measured.figures,
        }
    }
}
