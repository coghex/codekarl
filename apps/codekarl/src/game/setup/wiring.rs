//! View wiring, core construction and history builder for prepared games.

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use ck_economy::Rules;
use ck_sim::{Date, GameTime, Scheduler, Simulation};

#[cfg(test)]
use super::SchedulerInputs;
use super::{
    Prepared, UNRECOVERABLE_SYSTEMS, WeatherData, english_place_names, hours_of, named_census_rows,
    place_names, validate_weather_list,
};
use crate::game::{
    GameCommand, GameState, apply,
    core::{Core, Outputs, Rebuild},
    economy,
    gameplay::{Gameplay, GameplayWiring},
    saves::Identity,
    view,
};

/// What the view builder needs: the economy and character views of a state are built from these (CK-375, CK-377).
pub(in crate::game) struct ViewWiring {
    pub(super) rules: Option<Arc<Rules>>,
    pub(super) weather: Option<Arc<WeatherData>>,
    pub(super) place_ids: Vec<String>,
    pub(super) land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    pub(super) place_names: Arc<BTreeMap<String, String>>,
    /// The English-first name of each place by id: its English name, else its local one (CK-423).
    pub(super) place_names_english: Arc<BTreeMap<String, String>>,
    pub(super) houses: Arc<ck_characters::figures::Houses>,
    pub(super) slots: Arc<BTreeMap<String, String>>,
    /// Where the current archive reader is: a load replaces what it holds before the next view is built.
    pub(super) archive_cell: crate::game::character_storage::SourceCell,
    /// Where the current life-log reader is, replaced by a load like the archive reader.
    pub(super) log_cell: crate::game::character_storage::LogCell,
    pub(super) start_year: u16,
    pub(super) start_month: u8,
}

impl Prepared {
    /// The view builder's inputs.
    pub(in crate::game) fn view_wiring(&self) -> ViewWiring {
        let place_ids: Vec<String> = self
            .scenario
            .locations
            .iter()
            .map(|location| location.id.clone())
            .collect();
        let land_by_place = if let Some(rules) = self.economy_rules.as_deref() {
            economy::land_counts(&self.scenario, rules)
                .expect("the already-loaded scenario has valid catchments")
                .into_iter()
                .enumerate()
                .map(|(index, land)| (self.scenario.locations[index].id.clone(), land))
                .collect::<BTreeMap<_, _>>()
        } else {
            BTreeMap::new()
        };
        ViewWiring {
            rules: self.economy_rules.clone(),
            weather: self.weather.clone(),
            place_ids,
            land_by_place,
            place_names: Arc::new(place_names(&self.scenario)),
            place_names_english: Arc::new(english_place_names(&self.scenario)),
            houses: Arc::clone(&self.houses),
            slots: Arc::clone(&self.slots),
            archive_cell: Arc::clone(&self.archive_cell),
            log_cell: Arc::clone(&self.log_cell),
            start_year: self.scenario.start.year,
            start_month: self.scenario.start.month,
        }
    }
}

impl ViewWiring {
    /// The check a loaded state's building levels pass before it is installed (CK-406): every level record fits its method, and the
    /// carries are below their denominators, which depend on each place's mean fertility.
    pub(in crate::game) fn level_validation(
        &self,
    ) -> impl Fn(&mut GameState, Date) -> Result<(), String> + Send + 'static {
        let rules = self.rules.clone();
        let weather = self.weather.clone();
        let lands = self.land_by_place.clone();
        move |state, date| {
            validate_weather_list(weather.as_deref(), &state.lows)?;
            match rules.as_deref() {
                Some(rules) => {
                    ck_economy::validate_level_records(rules, &state.economy)?;
                    ck_economy::validate_water_access(rules, &lands, &state.economy)?;
                    ck_economy::ore_claims::validate_saved_claims(rules, &lands, &state.economy)?;
                    ck_economy::validate_switch_years(&state.economy, date.year, date.month)?;
                    ck_economy::boat_wear::set_ways(rules, &lands, &mut state.economy)?;
                    ck_economy::local_tools::fill(rules, &lands, &mut state.economy);
                    ck_economy::boat_wear::validate(rules, &state.economy, date)
                }
                None => Ok(()),
            }
        }
    }
}

/// The economy view of a state, with the characters built with it so that they carry the same revision (CK-375 §1) and, for the relations tab,
/// the live records and the archive as published now (CK-377 §1).
pub(in crate::game) fn view_builder(
    wiring: ViewWiring,
) -> crate::game::core::ViewBuilder<GameState> {
    Box::new(move |state: &GameState, date| {
        let census = GameTime::from_date(date)
            .ok()
            .and_then(|when| named_census_rows(state, when).ok());
        let mut view = view::build_with_census(
            wiring.rules.as_deref(),
            &state.economy,
            &wiring.place_ids,
            &wiring.land_by_place,
            date,
            census.as_ref(),
        );
        view.mark_seeded_opening_month((wiring.start_year, wiring.start_month));
        if let Some(weather) = &wiring.weather {
            weather.add_to_view(&mut view, date);
        }
        if let Some(rules_arc) = wiring.rules.as_ref() {
            let rules: &Rules = rules_arc;
            view.characters = crate::game::character_view::build(
                &state.characters,
                &state.economy,
                &crate::game::character_view::Inputs {
                    rules,
                    places: &wiring.place_names,
                    english: &wiring.place_names_english,
                    houses: &wiring.houses,
                    slots: &wiring.slots,
                },
                date,
            );
            // The relations tab reads this publication's world and keeps its archive readable. A failed archive read leaves the view without
            // one, and the tab refuses.
            let archive = wiring
                .archive_cell
                .lock()
                .ok()
                .and_then(|held| held.clone())
                .and_then(|source| source.view().ok());
            // The life log as published now: the records completely written so far, and no later one (CK-378 §2). A failed read leaves the
            // view without one, and `game.character_log` refuses.
            view.characters.log = wiring
                .log_cell
                .lock()
                .ok()
                .and_then(|held| held.clone())
                .and_then(|source| source.view().ok());
            view.characters.relations = crate::game::character_relations::RelationsFacts::build(
                &state.characters,
                &state.economy,
                &crate::game::character_relations::FactsInputs {
                    rules: rules_arc,
                    places: &wiring.place_names,
                    english: &wiring.place_names_english,
                    houses: &wiring.houses,
                    slots: &wiring.slots,
                    archive,
                    start_year: wiring.start_year,
                },
                date,
            );
        }
        view
    })
}

/// A core over a prepared game with the real view builder and storage, for tests of a load: the scheduler has no systems.
#[cfg(test)]
pub(in crate::game) fn test_core(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
) -> Core<GameState, GameCommand> {
    core_over(prepared, identity_saves, outputs, Scheduler::new)
}

/// The same, with the scheduler the running game builds after a load: its daily system, with the map's land, quality and shelter.
#[cfg(test)]
pub(in crate::game) fn test_core_running(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
) -> Core<GameState, GameCommand> {
    let inputs = SchedulerInputs::new(&prepared);
    core_over(prepared, identity_saves, outputs, move || {
        inputs.scheduler()
    })
}

/// What a core is built from, taken from a prepared game: the running game, the tests of a load and the benchmark (CK-647) build theirs
/// from the same parts, so they run and show the same game.
pub(super) struct CoreParts {
    pub(super) wiring: ViewWiring,
    pub(super) rules: Option<Arc<Rules>>,
    pub(super) routes: Option<Arc<crate::game::trade_ways::TradeRoutes>>,
    pub(super) stretch_ids: std::collections::BTreeSet<u64>,
    pub(super) simulation: Simulation<GameState, GameCommand>,
    pub(super) identity: Identity,
    pub(super) saves: PathBuf,
    pub(super) initial: (
        ck_sim::MapLayers,
        crate::game::events::Fixture,
        ck_sim::LogChoices,
    ),
    pub(super) storage: crate::game::character_storage::Storage,
}

impl CoreParts {
    /// The parts, and beside them the history and the gameplay VM's wiring, which not every core has.
    pub(super) fn split(
        prepared: Prepared,
    ) -> (Self, crate::game::history::Recorder, Option<GameplayWiring>) {
        let wiring = prepared.view_wiring();
        let stretch_ids = prepared
            .simulation
            .state()
            .stretches
            .keys()
            .copied()
            .collect();
        let Prepared {
            identity,
            simulation,
            layers,
            log_choices,
            gameplay,
            economy_rules,
            events,
            saves,
            storage,
            history,
            trade_routes,
            ..
        } = prepared;
        let parts = Self {
            wiring,
            rules: economy_rules,
            routes: trade_routes,
            stretch_ids,
            simulation,
            identity,
            saves,
            initial: (layers, events, log_choices),
            storage,
        };
        (parts, history, gameplay)
    }

    /// The core, with everything a snapshot shows but the history. `runtime` is told the seed of each game that is loaded.
    pub(super) fn core(
        self,
        scheduler: impl Fn() -> Scheduler<GameState> + Send + 'static,
        runtime: Option<Arc<Gameplay>>,
        outputs: Outputs,
    ) -> Core<GameState, GameCommand> {
        let Self {
            wiring,
            rules,
            routes,
            stretch_ids,
            simulation,
            identity,
            saves,
            initial,
            storage,
        } = self;
        let level_validation = wiring.level_validation();
        let hourly_weather = wiring.weather.clone();
        let expedition_rules = rules.clone();
        let commit_routes = routes.clone();
        Core::new_with_events(
            simulation,
            identity,
            saves,
            Rebuild {
                scheduler: Box::new(scheduler),
                reset: Box::new(move |seed| {
                    if let Some(runtime) = &runtime {
                        runtime.set_seed(seed);
                    }
                    // The load commits: its routes take the place of the running game's (CK-478 rule 6).
                    if let Some(routes) = &commit_routes {
                        routes.install_staged();
                    }
                }),
                apply,
            },
            outputs,
            Some(view_builder(wiring)),
            Some(Box::new(move |state: &GameState, date| {
                hourly_weather
                    .as_ref()
                    .map(|weather| weather.hourly(&state.lows, date))
                    .unwrap_or_default()
            })),
            initial,
        )
        .with_trade_views({
            let cache = expedition_rules.as_deref().map(|r| {
                std::sync::Mutex::new(crate::game::trade_panel::TradeSnapshotCache::new(r))
            });
            let empty_exp = Arc::new(Vec::new());
            let empty_trade = Arc::new(Vec::new());
            move |state: &GameState, now, include_expeditions| match (
                expedition_rules.as_deref(),
                cache.as_ref(),
            ) {
                (Some(rules), Some(cache)) => {
                    let mut guard = cache
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.build(&state.economy, rules, now, include_expeditions)
                }
                _ => (Arc::clone(&empty_exp), Arc::clone(&empty_trade)),
            }
        })
        .with_state_validation(move |state: &mut GameState, date| {
            crate::game::stretch::validate(&state.stretches, &stretch_ids)?;
            level_validation(state, date)?;
            // A load's routes are worked from the stretches it holds, beside the running game's, and put in place when the load commits
            // (CK-478 rule 6).
            if let Some(routes) = &routes {
                routes.stage(crate::game::travel::current_way_states(&state.stretches))?;
            }
            if let Some(rules) = rules.as_deref() {
                ck_economy::rehydrate_market_prices(rules, &mut state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_culture_goods(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_death_plans(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_fuel_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_food_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_supper_state_at(rules, &state.economy, hours_of(date)?)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_wage_state(rules, &state.economy)
                    .map_err(|e| e.to_string())?;
                ck_economy::validate_trade_state_at(rules, &state.economy, hours_of(date)?)
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .with_character_storage(storage, crate::game::character_storage::Storage::validate)
        .with_unrecoverable_systems(UNRECOVERABLE_SYSTEMS)
    }
}

#[cfg(test)]
pub(super) fn core_over(
    prepared: Prepared,
    identity_saves: PathBuf,
    outputs: Outputs,
    scheduler: impl Fn() -> Scheduler<GameState> + Send + 'static,
) -> Core<GameState, GameCommand> {
    let history_rules = prepared.economy_rules.clone();
    let (mut parts, history, _) = CoreParts::split(prepared);
    parts.saves = identity_saves;
    parts
        .core(scheduler, None, outputs)
        .with_history(history, history_builder(history_rules))
}

pub(super) fn history_builder(
    rules: Option<Arc<Rules>>,
) -> crate::game::core::HistoryBuilder<GameState> {
    Box::new(move |state, year, month| {
        rules.as_ref().map_or_else(
            || crate::game::history::MonthRecord {
                year,
                month,
                places: Vec::new(),
            },
            |rules| crate::game::history::MonthRecord::sample(rules, &state.economy, year, month),
        )
    })
}
