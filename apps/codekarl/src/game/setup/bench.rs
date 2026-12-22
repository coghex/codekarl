//! The game the simulation benchmark runs (CK-647): the ordinary core over a new game, ticked by the hour with no clock, window,
//! gameplay script or history recorder. What it costs is the caller's to measure; nothing here reads a counter.

mod copies;

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use ck_economy::{EconomyState, Rules};
use ck_log::Level;
use ck_sim::{Date, GameTime};
use serde::Serialize;

use super::{CoreParts, GameConfig, Prepared, Request, SchedulerInputs, prepare_inner};
use crate::game::{
    GameCommand, GameState,
    core::{Core, Outputs},
    history::MonthRecord,
    history_view,
    phases::Phases,
};

/// A prepared game, ready to run its first hour.
pub(crate) struct Game {
    core: Core<GameState, GameCommand>,
    rules: Arc<Rules>,
    /// When the run began.
    start: Date,
    /// The errors the game logged and the terminal failure it reported, in order.
    failures: Failures,
    /// The economy's expedition counter when the preparation ended.
    trips_before: u64,
}

type Failures = Arc<Mutex<Vec<String>>>;

fn record(failures: &Failures, message: String) {
    failures
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(message);
}

/// Why a prepared game is not measured, if it is not.
fn refusal(start: Date, hours: u64, places: usize, looks: bool, network: bool) -> Option<String> {
    if start.hour != 0 {
        return Some(format!(
            "the scenario starts at {:02}:00; the days measured are whole ones, from 00:00",
            start.hour
        ));
    }
    let last = GameTime::from_date(start)
        .ok()
        .and_then(|time| time.hours().checked_add(hours)?.checked_sub(1))
        .map(GameTime::from_hours);
    if last.is_none_or(|time| time.date().is_err()) {
        return Some("the run would end after the end of the calendar".to_owned());
    }
    if places == 0 {
        return Some("the scenario has no active economy places".to_owned());
    }
    if !looks {
        return Some("the scenario's rules have trader looks off".to_owned());
    }
    if !network {
        return Some("the scenario has no travel network".to_owned());
    }
    None
}

impl Game {
    /// A new game of `scenario`, whose files all lie under `scratch`, for a run of `hours`. With `copies`, the game is first checked to be
    /// that many separate copies of Ireland.
    ///
    /// # Errors
    /// Whatever stops an ordinary new game, or the reason this one is not measured.
    pub(crate) fn prepare(
        scenario: &Path,
        seed: u64,
        copies: Option<u32>,
        hours: u64,
        scratch: &Path,
        phases: Phases,
    ) -> Result<Self, String> {
        let prepared = new_game(scenario, seed, scratch, &phases)?;
        if let Some(copies) = copies {
            let inputs = SchedulerInputs::new(&prepared);
            copies::check(&prepared, &inputs, copies, copies::IRELAND_PLACES)?;
        }
        Self::over(prepared, hours, phases)
    }

    /// The game over `prepared`, with the expedition layer shown.
    fn over(mut prepared: Prepared, hours: u64, phases: Phases) -> Result<Self, String> {
        let start = prepared
            .simulation
            .date()
            .map_err(|error| error.to_string())?;
        let economy = &prepared.simulation.state().economy;
        let trips_before = economy.trade.expeditions;
        let places = economy.places.len();
        let rules = prepared.economy_rules.clone();
        if let Some(reason) = refusal(
            start,
            hours,
            places,
            rules.as_ref().is_some_and(|rules| rules.expedition.looks),
            prepared.trade_routes.is_some(),
        ) {
            return Err(reason);
        }
        let rules = rules.ok_or("the scenario has no economy rules")?;
        prepared.layers.expeditions = true;
        let failures = Failures::default();
        let (logged, failed) = (Arc::clone(&failures), Arc::clone(&failures));
        let outputs = Outputs {
            log: Box::new(move |level, message| {
                if level == Level::Error {
                    record(&logged, message);
                }
            }),
            publish: Box::new(drop),
            fail: Box::new(move |message| record(&failed, message)),
        };
        let inputs = SchedulerInputs::new(&prepared);
        let (parts, _, _) = CoreParts::split(prepared);
        let core = parts
            .core(move || inputs.scheduler(), None, outputs)
            .with_month_view()
            .with_phases(phases);
        Ok(Self {
            core,
            rules,
            start,
            failures,
            trips_before,
        })
    }

    /// The hour that runs next.
    pub(crate) fn date(&self) -> Result<Date, String> {
        self.core
            .simulation()
            .date()
            .map_err(|error| error.to_string())
    }

    /// The places that have an economy.
    pub(crate) fn active_places(&self) -> usize {
        self.core.simulation().state().economy.places.len()
    }

    /// Runs one hour, as the ordinary game does when one is due.
    pub(crate) fn run_hour(&mut self) {
        self.core.run_hour();
    }

    /// Whether the last hour left the game able to go on.
    ///
    /// # Errors
    /// What the game logged and reported, if it paused for an error or failed.
    pub(crate) fn check(&self) -> Result<(), String> {
        if !self.core.stopped() {
            return Ok(());
        }
        let causes = self
            .failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .join("; ");
        Err(if causes.is_empty() {
            "the game stopped and gave no cause".to_owned()
        } else {
            format!("the game stopped: {causes}")
        })
    }

    /// The figures of the state as it is now, which a later version's are compared with.
    ///
    /// # Errors
    /// A date outside the calendar.
    pub(crate) fn figures(&self) -> Result<Figures, String> {
        let simulation = self.core.simulation();
        // The runs are whole days, so the last hour run is in the month that is still open.
        let last = GameTime::from_hours(simulation.time().hours().saturating_sub(1))
            .date()
            .map_err(|error| error.to_string())?;
        let economy = &simulation.state().economy;
        let sample = MonthRecord::sample(&self.rules, economy, last.year, last.month);
        let mut by_kind = BTreeMap::<String, u64>::new();
        for pop in sample.places.iter().flat_map(|place| &place.pops) {
            *by_kind.entry(pop.kind.clone()).or_default() += pop.people;
        }
        // The counters also roll on a run's own first day when that is the first of a month, over a month nobody played.
        let closed = closed_month(self.start, last)
            .filter(|_| economy.places.iter().all(|place| place.counters.closed));
        Ok(Figures {
            population: Population {
                total: sample.places.iter().map(|place| place.people).sum(),
                workers: sample.places.iter().map(|place| place.workers).sum(),
                dependents: sample.places.iter().map(|place| place.dependents).sum(),
                by_kind,
            },
            last_closed_month: if let Some((year, month)) = closed {
                Monthly::Closed(ClosedMonth {
                    month: format!("{year:04}-{month:02}"),
                    births: sample.places.iter().map(|place| place.births).sum(),
                    deaths: sample.places.iter().map(|place| place.deaths).sum(),
                    goods_used: per_good(&sample, |good| good.used),
                })
            } else {
                Monthly::Open(UNAVAILABLE)
            },
            food_year: history_view::food_year(&sample.places),
            animals: living_animals(&self.rules, economy),
            trips_begun: economy.trade.expeditions.saturating_sub(self.trips_before),
            average_price_milli: average_prices(&sample),
        })
    }
}

/// The month before that of `last`, the last hour run, if the run that began at `start` played any of it.
fn closed_month(start: Date, last: Date) -> Option<(u16, u8)> {
    let before = if last.month == 1 {
        (last.year.checked_sub(1)?, 12)
    } else {
        (last.year, last.month - 1)
    };
    (before >= (start.year, start.month)).then_some(before)
}

/// Every living animal by kind, wherever it is: in a building's herd, held by a job, with an expedition as cargo or as a purchase
/// not yet packed, or part of a vehicle. A vehicle that is away stays in its home's list, so the expedition's own list of
/// vehicles is not counted. A slaughtered animal is goods, and is in none of these.
fn living_animals(rules: &Rules, economy: &EconomyState) -> BTreeMap<String, u64> {
    let mut living: BTreeMap<String, u64> = rules
        .herd_species
        .iter()
        .map(|species| (species.animal.clone(), 0))
        .collect();
    let mut add = |animal: &str, head: u64| {
        if let Some(total) = living.get_mut(animal) {
            *total += head;
        }
    };
    for place in &economy.places {
        let herds = place.buildings.iter().map(|building| &building.herds);
        for held in herds.chain(place.trade.jobs.iter().map(|job| &job.animals)) {
            for (species, head) in rules.herd_species.iter().zip(held) {
                add(&species.animal, *head);
            }
        }
        // An expedition's goods include its animals; of the goods, only those that are a herd's animal have a total.
        for trip in &place.trade.expeditions {
            for aboard in [&trip.cargo, &trip.received_live] {
                for (good, units) in rules.goods.iter().zip(aboard) {
                    add(&good.id, *units);
                }
            }
        }
        for vehicle in &place.trade.vehicles {
            for animal in &rules.vehicles[vehicle.kind as usize].animals {
                add(&animal.species, animal.count);
            }
        }
    }
    living
}

/// A new game of `scenario` with everything it writes under `scratch`.
fn new_game(
    scenario: &Path,
    seed: u64,
    scratch: &Path,
    phases: &Phases,
) -> Result<Prepared, String> {
    let config = GameConfig {
        scenario: scenario.to_owned(),
        saves: scratch.join("saves"),
        events_fixture: None,
    };
    prepare_inner(
        &Request {
            game: &config,
            vms: &[],
            load: None,
            seed: Some(seed),
        },
        || Ok(seed),
        &mut |_, _| {},
        false,
        phases,
    )
}

fn per_good(
    sample: &MonthRecord,
    figure: impl Fn(&crate::game::history::GoodRecord) -> u64,
) -> BTreeMap<String, u64> {
    let mut result = BTreeMap::<String, u64>::new();
    for good in sample.places.iter().flat_map(|place| &place.goods) {
        *result.entry(good.id.clone()).or_default() += figure(good);
    }
    result
}

#[expect(
    clippy::cast_precision_loss,
    reason = "Prices and places are far below 2^52, and the figures are compared only roughly."
)]
fn average_prices(sample: &MonthRecord) -> BTreeMap<String, f64> {
    let places = sample.places.len().max(1) as f64;
    per_good(sample, |good| good.price)
        .into_iter()
        .map(|(good, sum)| (good, sum as f64 / places))
        .collect()
}

/// What a figure says while it has no value.
const UNAVAILABLE: &str = "unavailable";

/// The state's figures at the end of a run.
#[derive(Debug, Serialize)]
pub(crate) struct Figures {
    population: Population,
    last_closed_month: Monthly,
    /// The food-year figure averaged over people, 1 for a whole year's food; none when no place has one.
    food_year: Option<f64>,
    animals: BTreeMap<String, u64>,
    /// The expeditions begun since the preparation ended.
    trips_begun: u64,
    average_price_milli: BTreeMap<String, f64>,
}

#[derive(Debug, Serialize)]
struct Population {
    total: u64,
    workers: u64,
    dependents: u64,
    by_kind: BTreeMap<String, u64>,
}

/// The figures of the last whole month, or the word that says none has closed.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Monthly {
    Closed(ClosedMonth),
    Open(&'static str),
}

#[derive(Debug, Serialize)]
struct ClosedMonth {
    month: String,
    births: u64,
    deaths: u64,
    goods_used: BTreeMap<String, u64>,
}

#[cfg(test)]
mod tests;
