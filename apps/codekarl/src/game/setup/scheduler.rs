//! Connecting a prepared game to its owner thread and assembling the simulation scheduler.

use std::{collections::BTreeMap, io, sync::Arc};

use ck_economy::Rules;
use ck_runtime::OwnerSpawn;
use ck_sim::{Cadence, Date, GameTime, Scheduler};

use super::{
    ArchiveCache, CHARACTER_STREAM, CoreParts, Prepared, WeatherData, degree_hours_for,
    history_builder, marriage_reach, max_recruit_range_m, nearby_places, place_names,
    register_economy_callback_with_context, register_supper, register_trade_hourly,
    run_character_passes_cached, run_named_hour, sea_neighbours, watched_census_rows,
};
use crate::game::{
    GameState,
    controls::SimControls,
    core::{ECONOMY_HOUR, Outputs},
    gameplay::{Gameplay, GameplayWiring},
    owner::{SimOwner, channel},
    phases::{Phase, Phases, within},
    slot::SimSlot,
};
use crate::lifecycle::emit;

/// A game wired to the run: the controls the UI link sends presses through, the slot it reads, and the owner to spawn.
pub(crate) struct Connected {
    /// The main thread's end of the control channel.
    pub(crate) controls: SimControls,
    /// The slot the owner publishes to.
    pub(crate) slot: Arc<SimSlot>,
    /// The owner, to be spawned after every configured VM.
    pub(crate) spawn: OwnerSpawn,
    pub(crate) gameplay: Option<GameplayWiring>,
}

/// What a game's scheduler is built from, kept to build it again after each load: the running game and the tests of a load during
/// play build their scheduler from the same inputs.
pub(super) struct SchedulerInputs {
    pub(super) runtime: Option<Arc<Gameplay>>,
    pub(super) rules: Option<Arc<Rules>>,
    pub(super) quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    pub(super) land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    pub(super) shelter_by_place: BTreeMap<String, u64>,
    pub(super) nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(super) reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(super) trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(super) place_names: BTreeMap<String, String>,
    pub(super) weather: Option<Arc<WeatherData>>,
    pub(super) characters_io: crate::game::character_storage::Handle,
    pub(super) trade_routes: Option<Arc<crate::game::trade_ways::TradeRoutes>>,
    pub(super) joint_maps: Arc<JointMaps>,
}

impl SchedulerInputs {
    pub(super) fn new(prepared: &Prepared) -> Self {
        let wiring = prepared.view_wiring();
        let land_by_place = wiring.land_by_place.clone();
        let quality_by_place = land_by_place
            .iter()
            .map(|(id, land)| {
                (
                    id.clone(),
                    ck_economy::FarmlandQuality::of(land).expect("validated map fertility"),
                )
            })
            .collect::<BTreeMap<_, _>>();
        let rules = prepared.economy_rules.clone();
        Self {
            runtime: prepared
                .gameplay
                .as_ref()
                .map(|wiring| Arc::clone(&wiring.runtime)),
            nearby_by_place: nearby_places(
                &prepared.scenario,
                rules.as_deref().map_or(0, max_recruit_range_m),
            ),
            trade_by_place: prepared.trade_by_place.clone(),
            reach_by_place: marriage_reach(
                &prepared.scenario,
                rules
                    .as_deref()
                    .map_or(0, |rules| rules.lifecycle.marriage.pool.far_m),
            ),
            place_names: place_names(&prepared.scenario),
            weather: wiring.weather.clone(),
            characters_io: Arc::clone(&prepared.characters_io),
            trade_routes: prepared.trade_routes.clone(),
            joint_maps: Arc::new(JointMaps::new(&prepared.scenario)),
            shelter_by_place: prepared.shelter_by_place.clone(),
            rules,
            quality_by_place,
            land_by_place,
        }
    }

    pub(super) fn scheduler(&self) -> Scheduler<GameState> {
        gameplay_scheduler_with_rules(
            self.runtime.as_ref(),
            self.rules.clone(),
            self.quality_by_place.clone(),
            self.land_by_place.clone(),
            self.shelter_by_place.clone(),
            self.nearby_by_place.clone(),
            self.reach_by_place.clone(),
            self.trade_by_place.clone(),
            self.place_names.clone(),
            self.weather.clone(),
            Some(Arc::clone(&self.characters_io)),
            self.trade_routes.clone(),
            Some(Arc::clone(&self.joint_maps)),
            &None,
        )
    }
}

#[cfg(test)]
pub(crate) fn scheduler_for_demography_test(prepared: &Prepared) -> Scheduler<GameState> {
    SchedulerInputs::new(prepared).scheduler()
}

/// Wires `prepared` to the run: `wake` wakes the main thread whenever the owner publishes.
pub(crate) fn connect(prepared: Prepared, wake: Arc<dyn Fn() + Send + Sync>) -> Connected {
    let scheduler_inputs = SchedulerInputs::new(&prepared);
    let history_rules = prepared.economy_rules.clone();
    let start = prepared.scenario.start;
    let (parts, history, gameplay) = CoreParts::split(prepared);
    let wiring_gameplay = gameplay.clone();
    let (sender, receiver) = channel();
    let controls = SimControls::with_wake(sender.clone(), Arc::clone(&wake));
    let history_host = controls.history().clone();
    let slot = SimSlot::new(wake);
    let owned_slot = Arc::clone(&slot);
    let spawn = OwnerSpawn::new("sim", move || {
        let publishing = Arc::clone(&owned_slot);
        let failing = Arc::clone(&owned_slot);
        let runtime = gameplay.as_ref().map(|wiring| Arc::clone(&wiring.runtime));
        let terminal_runtime = runtime.clone();
        let reset_runtime = runtime.clone();
        let build = move || {
            let outputs = Outputs {
                log: Box::new(|level, message| emit(level, "sim", format_args!("{message}"))),
                publish: Box::new(move |snapshot| publishing.publish(snapshot)),
                fail: Box::new(move |message| failing.fail(message)),
            };
            parts
                .core(move || scheduler_inputs.scheduler(), reset_runtime, outputs)
                .with_history(history, history_builder(history_rules))
                .with_history_host(history_host, start)
                .with_terminal_probe(move || {
                    terminal_runtime
                        .as_ref()
                        .and_then(|runtime| runtime.take_terminal_failure())
                })
        };
        SimOwner::spawn_with_gameplay(sender, receiver, owned_slot, build, runtime)
            .map(|owner| Box::new(owner) as Box<dyn ck_runtime::Owner>)
    });
    Connected {
        controls,
        slot,
        spawn,
        gameplay: wiring_gameplay,
    }
}

/// The game hour of a date the state validation is given, for checks of what the clock has already passed.
pub(super) fn hours_of(date: Date) -> Result<u64, String> {
    GameTime::from_date(date)
        .map(GameTime::hours)
        .map_err(|_| "the date is outside the calendar".to_owned())
}

/// Distance inputs for the two independent disease travel links.
pub(crate) struct JointMaps {
    pub(crate) roads: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) seas: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
}
impl JointMaps {
    pub(crate) fn new(scenario: &ck_map::Scenario) -> Self {
        let active: std::collections::BTreeSet<&str> = scenario
            .locations
            .iter()
            .filter(|location| !location.abandoned)
            .map(|location| location.id.as_str())
            .collect();
        let filter = |mut table: BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
            table.retain(|id, _| active.contains(id.as_str()));
            for neighbours in table.values_mut() {
                neighbours.retain(|place| active.contains(place.id.as_str()));
            }
            table
        };
        Self {
            roads: filter(nearby_places(scenario, 30_000)),
            seas: filter(sea_neighbours(scenario, 200_000)),
        }
    }
}

/// The systems registered below whose skipped step can never be made up: noon and supper each need the other's last one complete, and
/// noon needs all 24 hours of its birth and death plans. An error in one ends the run.
pub(super) const UNRECOVERABLE_SYSTEMS: &[&str] =
    &["economy.daily", "economy.supper", "demography.hour"];

/// Wire the shared noon plan and its character-first hourly application.
#[expect(
    clippy::too_many_arguments,
    reason = "The scheduler receives the scenario's immutable economy tables."
)]
#[expect(
    clippy::too_many_lines,
    reason = "Register the ordered named, anonymous and economy passes with their shared context."
)]
pub(super) fn register_joint_demography(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    quality: BTreeMap<String, ck_economy::FarmlandQuality>,
    land: BTreeMap<String, ck_economy::LandCounts>,
    shelter: BTreeMap<String, u64>,
    recruitment: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    storage: Option<crate::game::character_storage::Handle>,
    maps: Arc<JointMaps>,
    phases: &Phases,
) {
    register_supper(
        scheduler,
        Arc::clone(&rules),
        weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes),
        phases,
    );
    let mut archive_cache = ArchiveCache::default();
    let hour_rules = Arc::clone(&rules);
    let hour_quality = quality.clone();
    let hour_weather = weather.clone();
    let hour_storage = storage.clone();
    let hour_names = names.clone();
    let hour_phases = phases.clone();
    let phases = phases.clone();
    scheduler
        .register("demography.hour", Cadence::Hourly, move |state, tick| {
            let weather_phase = within(&hour_phases, Phase::Weather);
            let temperature = match &hour_weather {
                Some(weather) => weather.temperatures(tick.date()),
                None => state
                    .economy
                    .places
                    .iter()
                    .map(|place| (place.id.clone(), 140))
                    .collect(),
            };
            drop(weather_phase);
            run_named_hour(
                &hour_rules,
                state,
                tick.time(),
                tick.seed(),
                &temperature,
                &hour_names,
                hour_storage.as_ref(),
                &hour_phases,
            )?;
            let census = watched_census_rows(state, tick.time(), &hour_phases)?;
            let _phase = within(&hour_phases, Phase::PlaceHour);
            ck_economy::place_hour::apply(
                &hour_rules,
                &mut state.economy,
                &ck_economy::place_hour::Inputs {
                    quality: &hour_quality,
                    named: &census,
                    temperature: &temperature,
                    seed: tick.seed(),
                    when: tick.time(),
                },
            )
            .map_err(io::Error::other)?;
            Ok(())
        })
        .expect("demography hour name is unique");
    scheduler
        .register_with_streams(
            "economy.daily",
            Cadence::Daily { hour: ECONOMY_HOUR },
            &[CHARACTER_STREAM],
            move |state, tick| {
                let _phase = within(&phases, Phase::NoonEconomy);
                if state.economy.supper != ck_economy::SupperState::default() {
                    ck_economy::validate_supper_state_at(
                        &rules,
                        &state.economy,
                        tick.time().hours(),
                    )
                    .map_err(io::Error::other)?;
                }
                let degree_hours = degree_hours_for(weather.as_deref(), &rules, tick.date())
                    .map_err(io::Error::other)?;
                let census = watched_census_rows(state, tick.time(), &phases)?;
                let _food_ledger = ck_economy::run_joint_daily_economy(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &ck_economy::JointDailyInputs {
                        named: &census,
                        quality: &quality,
                        shelter: &shelter,
                        recruitment: &recruitment,
                        disease_neighbours: &maps.roads,
                        disease_sea_neighbours: &maps.seas,
                        land: &land,
                        trade: &trade,
                        degree_hours: &degree_hours,
                        seed: tick.seed(),
                        latitudes: &weather
                            .as_deref()
                            .map_or_else(BTreeMap::new, WeatherData::latitudes),
                        marriage_law: false,
                        grazing: ck_economy::grazing::GrazingAccess::all_open(),
                    },
                )
                .map_err(io::Error::other)?;
                let _characters = within(&phases, Phase::NoonCharacters);
                state
                    .characters
                    .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
                    .map_err(io::Error::other)?;
                let seed = tick.stream(CHARACTER_STREAM)?.draw();
                state
                    .characters
                    .run_named_rickets(&state.economy, &rules.food_energy, seed, tick.time())
                    .map_err(io::Error::other)?;
                run_character_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &reach,
                    &names,
                    storage.as_ref(),
                    &mut archive_cache,
                )
            },
        )
        .expect("economy day name is unique");
}

#[expect(
    clippy::too_many_arguments,
    reason = "the rules and each place table the daily pass reads, the place names and the storage handle"
)]
pub(super) fn gameplay_scheduler_with_rules(
    gameplay: Option<&Arc<Gameplay>>,
    rules: Option<Arc<Rules>>,
    quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    shelter_by_place: BTreeMap<String, u64>,
    nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    characters_io: Option<crate::game::character_storage::Handle>,
    trade_routes: Option<Arc<crate::game::trade_ways::TradeRoutes>>,
    joint_maps: Option<Arc<JointMaps>>,
    phases: &Phases,
) -> Scheduler<GameState> {
    let mut scheduler = Scheduler::<GameState>::new();
    if let Some(weather) = weather.clone() {
        let phases = phases.clone();
        scheduler
            .register("weather.hourly", Cadence::Hourly, move |state, tick| {
                let _phase = within(&phases, Phase::Weather);
                weather.step_lows(&mut state.lows, tick.date());
                Ok(())
            })
            .expect("weather system name is unique");
    }
    if let Some(rules) = rules {
        let trade_quality = quality_by_place.clone();
        let trade_latitudes = weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes);
        let ageing_phases = phases.clone();
        scheduler
            .register(
                "characters.population_ageing",
                Cadence::Daily { hour: 0 },
                move |state, tick| {
                    let _phase = within(&ageing_phases, Phase::MidnightAgeing);
                    let populations = ck_characters::Ledger::new(&mut state.economy);
                    state
                        .characters
                        .run_named_age_crossings(&populations, tick.time())
                        .map_err(|error| {
                            Box::new(error) as Box<dyn std::error::Error + Send + Sync>
                        })
                },
            )
            .expect("character population ageing system name is unique");
        if let Some(maps) = joint_maps {
            register_joint_demography(
                &mut scheduler,
                Arc::clone(&rules),
                quality_by_place,
                land_by_place,
                shelter_by_place,
                nearby_by_place,
                reach_by_place,
                trade_by_place,
                place_names,
                weather,
                characters_io,
                maps,
                phases,
            );
        } else {
            register_economy_callback_with_context(
                &mut scheduler,
                Arc::clone(&rules),
                quality_by_place,
                land_by_place,
                shelter_by_place,
                nearby_by_place,
                reach_by_place,
                trade_by_place,
                place_names,
                weather,
                characters_io,
            );
        }
        register_trade_hourly(
            &mut scheduler,
            Arc::clone(&rules),
            trade_routes,
            trade_quality,
            trade_latitudes,
            phases,
        );
    } else {
        scheduler
            .register(
                "economy.daily",
                Cadence::Daily { hour: ECONOMY_HOUR },
                |_, _| Ok(()),
            )
            .expect("the economy system name is unique");
    }
    if let Some(gameplay) = gameplay {
        register_gameplay_lua_callbacks(&mut scheduler, gameplay);
    }
    scheduler
}

pub(crate) fn register_gameplay_lua_callbacks(
    scheduler: &mut Scheduler<GameState>,
    gameplay: &Arc<Gameplay>,
) {
    let monthly = Arc::clone(gameplay);
    scheduler
        .register(
            "gameplay.on_month",
            Cadence::Daily { hour: ECONOMY_HOUR },
            move |_, tick| {
                if tick.date().day != 1 {
                    return Ok(());
                }
                monthly
                    .call("on_month", tick.date(), tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
            },
        )
        .expect("the gameplay monthly system name is unique");
    let daily = Arc::clone(gameplay);
    scheduler
        .register(
            "gameplay.on_day",
            Cadence::Daily { hour: ECONOMY_HOUR },
            move |_, tick| {
                daily
                    .call("on_day", tick.date(), tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
            },
        )
        .expect("the gameplay daily system name is unique");
}
