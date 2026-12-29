//! Travel rules, tidal-stretch validation, trade routes, opening trade and hourly trader passes.

use std::{collections::BTreeMap, io, path::Path, sync::Arc};

use ck_economy::Rules;
use ck_log::Level;
use ck_sim::{Cadence, GameTime, Scheduler};

use crate::game::{
    GameState,
    phases::{Looks, Phase, Phases, within},
};

/// A game with economy rules but no tide (its weather rules are absent, so there is no cosine table to compute it over) cannot play a
/// scenario that has a tidal stretch: every strand would be open, which is not a tide (CK-493 rule 3). A scenario with none needs no tide.
pub(crate) fn require_the_tide_for_tidal_stretches(
    scenario: &ck_map::Scenario,
    rules: Option<&Rules>,
) -> Result<(), String> {
    if has_a_tidal_stretch(scenario) && rules.is_some_and(|rules| rules.tide.is_none()) {
        return Err(
            "[game] the scenario has a tidal stretch and the game has no weather rules to compute its tide over"
                .to_owned(),
        );
    }
    Ok(())
}

/// The travel rules of an asset root, with the tide computed over the cosine table of that root's weather rules (CK-493 rule 3): the
/// table the economy's rules compute the party's tide over when they load from the same root, so planning and movement agree.
pub(crate) fn load_travel_rules(
    asset_root: &Path,
    scenario: &ck_map::Scenario,
) -> Result<ck_sim::travel::TravelRules, String> {
    let travel = std::fs::read_to_string(asset_root.join("game/travel.toml"))
        .map_err(|error| format!("[game] game/travel.toml: {error}"))?;
    let invalid = |error: String| format!("[game] game/travel.toml: {error}");
    // A network with no tidal stretch plans without a tide, and never opens the weather rules: the travel rules are validated all the
    // same (the removed key refused by name), and a weather file that is absent or malformed is not this planning's concern (CK-493
    // rule 3). Only a tidal stretch needs the cosine table to compute its tide over.
    if !has_a_tidal_stretch(scenario) {
        return ck_sim::travel::TravelRules::parse(&travel).map_err(invalid);
    }
    let weather = match std::fs::read_to_string(asset_root.join("game/weather.toml")) {
        Ok(text) => ck_sim::weather::WeatherRules::parse(&text)
            .map_err(|error| format!("[game] game/weather.toml: {error}"))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(
                "[game] the scenario has a tidal stretch and the game has no weather rules to compute its tide over"
                    .to_owned(),
            );
        }
        Err(error) => return Err(format!("[game] game/weather.toml: {error}")),
    };
    ck_sim::travel::TravelRules::parse_with_cosine(&travel, &weather.cosine).map_err(invalid)
}

/// Whether a scenario's network has a tidal stretch.
fn has_a_tidal_stretch(scenario: &ck_map::Scenario) -> bool {
    scenario
        .network
        .as_ref()
        .is_some_and(|network| network.stretches.iter().any(|stretch| stretch.tidal))
}

/// The routes the traders' looks read (CK-433, CK-478): the game's one store over the travel network, made only when the rules have looks on, which the shipped rules do not until
/// part F opens a game with its first looks, so a game without them reads no travel rules and holds no copy of the map.
pub(crate) fn trade_routes(
    scenario: &ck_map::Scenario,
    asset_root: &Path,
    rules: Option<&Rules>,
    neighbours: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
) -> Result<Option<Arc<crate::game::trade_ways::TradeRoutes>>, String> {
    let Some(rules) = rules.filter(|rules| rules.expedition.looks) else {
        return Ok(None);
    };
    if scenario.network.is_none() {
        return Ok(None);
    }
    let travel = load_travel_rules(asset_root, scenario)?;
    let reach = crate::game::trade_ways::Reach::of(&travel, rules);
    Ok(Some(crate::game::trade_ways::TradeRoutes::new(Arc::new(
        crate::game::trade_ways::TradeNetwork {
            scenario: scenario.clone(),
            rules: travel,
            neighbours: neighbours.clone(),
            radius_m: rules.expedition.visit_radius_m,
            reach,
        },
    ))))
}

/// Opens a new game with trade under way (CK-434, trade spec part F): after the herds are set and the people made, before the first tick,
/// the pops are given the goods of the opening and the nobles and monasteries their fleets, and every trader looks once. A game whose rules
/// have no looks, or whose scenario has no network, opens as before. A saved game is never opened again: its state already holds it.
#[expect(
    clippy::too_many_arguments,
    reason = "The opening receives the handoff, first-day weather and app route context explicitly."
)]
pub(super) fn open_trade(
    rules: Option<&Rules>,
    network: Option<&Arc<crate::game::trade_ways::TradeRoutes>>,
    scenario: &ck_map::Scenario,
    economy: &mut ck_economy::EconomyState,
    handoff: Option<&ck_economy::opening_replay::StageAHandoff>,
    degree_hours: &BTreeMap<String, u64>,
    start: GameTime,
    seed: u64,
    log: &mut dyn FnMut(Level, String),
) -> Result<(), String> {
    let Some(rules) = rules else {
        return Ok(());
    };
    let handoff = handoff.ok_or("opening handoff missing")?;
    if let Some(routes) = network.filter(|_| rules.expedition.looks) {
        // The game's own routes: worked here for the new game's stretches and read by the hourly trade system afterwards.
        let mut ways = routes.lock();
        ways.begin(crate::game::trade_ways::starting_states(scenario))
            .map_err(|error| format!("[game] the routes of the opening of trade: {error}"))?;
        let report = ck_economy::run_opening(
            rules,
            economy,
            handoff,
            Some(degree_hours),
            start.hours(),
            seed,
            &mut *ways,
            &mut (),
        )
        .map_err(|error| format!("[game] the opening of trade: {error}"))?;
        log(
            Level::Info,
            format!(
                "opening: {} vehicles given, {} trips chosen ({} started), {} traders without a trip",
                report.fleets.len() as u64 + report.looks.given,
                report.looks.jobs,
                report.looks.started.len(),
                report.looks.idle.len(),
            ),
        );
    } else {
        ck_economy::finalize_opening_cold(rules, economy, Some(degree_hours))
            .map_err(|error| error.to_string())?;
    }
    ck_economy::place_hour::opening(
        rules,
        economy,
        start.date().map_err(|error| error.to_string())?.hour,
    )
    .map_err(|error| error.to_string())
}

pub(super) fn log_opening_readiness(
    rules: &Rules,
    economy: &ck_economy::EconomyState,
    handoff: &ck_economy::opening_replay::StageAHandoff,
    log: &mut dyn FnMut(Level, String),
) -> Result<(), String> {
    let report = ck_economy::opening_replay::readiness_report(rules, economy, handoff)
        .map_err(|error| error.to_string())?;
    log(
        Level::Info,
        format!(
            "opening readiness fuel: {} places with no personal fuel",
            report.fuel.len()
        ),
    );
    for row in report.fuel {
        log(Level::Debug, format!("opening readiness fuel: {row:?}"));
    }
    for row in report.food {
        log(
            Level::Info,
            format!(
                "opening readiness food: {} {}/{} cohorts with no reachable food",
                row.kind,
                row.zero_food.len(),
                row.count
            ),
        );
        for (place, pop) in row.zero_food {
            log(
                Level::Debug,
                format!("opening readiness food: {} {place} pop {pop}", row.kind),
            );
        }
    }
    for row in report.production {
        log(
            Level::Info,
            format!(
                "opening readiness production: {} {}/{} places made any",
                row.good, row.made, row.able
            ),
        );
    }
    Ok(())
}

/// The trade systems' hour (CK-431, trade spec 11c.1): builds that are done complete, ready jobs start, expired jobs are given up. The
/// scheduler runs a tick's daily systems before its hourly ones, so at noon this follows the economy's daily step.
pub(crate) fn register_trade_hourly(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    routes: Option<Arc<crate::game::trade_ways::TradeRoutes>>,
    quality: BTreeMap<String, ck_economy::FarmlandQuality>,
    latitudes: BTreeMap<String, i32>,
    phases: &Phases,
) {
    // The traders' looks (CK-433, part D) run after the hour's jobs when the rules have them on and the game has a network to look at;
    // the routes they read are the game's own (the opening worked them) and are kept while no stretch's state changes.
    let routes = routes.filter(|_| rules.expedition.looks);
    let phases = phases.clone();
    scheduler
        .register("economy.trade", Cadence::Hourly, move |state, tick| {
            let _phase = within(&phases, Phase::TradeHour);
            let result = match routes.as_ref() {
                Some(routes) => {
                    let mut ways = routes.lock();
                    ways.begin(crate::game::travel::current_way_states(&state.stretches))
                        .map_err(|problem| ck_economy::DataError {
                            file: "travel network".to_owned(),
                            entry: "trade.routes".to_owned(),
                            problem,
                        })
                        .and_then(|()| {
                            ck_economy::run_trade_hour_with_looks_and_quality(
                                &rules,
                                &mut state.economy,
                                tick.date(),
                                &mut *ways,
                                &mut Looks(&phases),
                                Some(&quality),
                                &latitudes,
                            )
                        })
                }
                None => ck_economy::run_trade_hour_with_quality(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &quality,
                ),
            };
            result
                .map_err(io::Error::other)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)
        })
        .expect("the trade system name is unique");
}
