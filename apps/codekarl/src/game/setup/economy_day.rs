//! Daily economy tables, degree-hour lookup, daily economy execution and supper scheduling.

use std::{collections::BTreeMap, io, sync::Arc};

use ck_economy::Rules;
use ck_sim::{Cadence, Date, Scheduler};

use super::{
    ArchiveCache, CHARACTER_STREAM, WeatherData, max_recruit_range_m, nearby_places,
    run_character_passes_cached, run_pre_economy_passes_cached, trade_neighbours, visit_radius_m,
};
use crate::game::{
    GameState,
    core::ECONOMY_HOUR,
    economy,
    phases::{Phase, Phases, within},
};

/// The economy's daily system with the character storage published through `handle`, as the running game has it.
#[cfg(test)]
pub(crate) fn register_economy_callback_with_storage(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    handle: crate::game::character_storage::Handle,
) {
    register_economy_callback_with_context(
        scheduler,
        rules,
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        None,
        Some(handle),
    );
}

#[cfg(test)]
pub(crate) fn register_economy_callback(scheduler: &mut Scheduler<GameState>, rules: Arc<Rules>) {
    register_economy_callback_with_context(
        scheduler,
        rules,
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        None,
        None,
    );
}

/// The tables each place's daily economy step reads, built once from the scenario and the rules: the game's setup and the year witness
/// of `economy-soak --looks` both build them here, so the witness cannot drift from the game's day.
#[expect(
    clippy::struct_field_names,
    reason = "Each table keeps the name the economy's daily step gives its argument."
)]
pub(crate) struct DayTables {
    pub(crate) quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    pub(crate) land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    pub(crate) shelter_by_place: BTreeMap<String, u64>,
    pub(crate) nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
}

impl DayTables {
    /// The tables of a scenario; empty where the assets have no economy rules.
    pub(crate) fn build(
        scenario: &ck_map::Scenario,
        rules: Option<&Rules>,
    ) -> Result<Self, String> {
        let by_id = |index: usize| scenario.locations[index].id.clone();
        let (mut quality_by_place, mut land_by_place, mut shelter_by_place) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        if let Some(rules) = rules {
            for (index, land) in economy::land_counts(scenario, rules)?
                .into_iter()
                .enumerate()
            {
                quality_by_place.insert(
                    by_id(index),
                    ck_economy::FarmlandQuality::of(&land).map_err(|error| error.to_string())?,
                );
                shelter_by_place.insert(
                    by_id(index),
                    ck_economy::natural_shelter(rules, &land).map_err(|error| error.to_string())?,
                );
                land_by_place.insert(by_id(index), land);
            }
        }
        Ok(Self {
            quality_by_place,
            land_by_place,
            shelter_by_place,
            nearby_by_place: nearby_places(scenario, rules.map_or(0, max_recruit_range_m)),
            trade_by_place: trade_neighbours(scenario, visit_radius_m(rules)),
        })
    }
}

/// Each place's noon-to-noon heating degree-hours for the economy's day, as the game computes them from the shipped climate; none where
/// the scenario has no weather, which the economy reads as zero.
///
/// # Errors
/// A weather day outside the calendar.
pub(crate) fn degree_hours_for(
    weather: Option<&WeatherData>,
    rules: &Rules,
    date: Date,
) -> Result<BTreeMap<String, u64>, String> {
    Ok(weather
        .map(|data| data.daily_degree_hours(date, rules.fuel_heat_base_tenths))
        .transpose()?
        .unwrap_or_default())
}

/// What one day of the economy reads besides the rules and the state.
pub(crate) struct DayInputs<'a> {
    pub(crate) quality_by_place: &'a BTreeMap<String, ck_economy::FarmlandQuality>,
    pub(crate) shelter_by_place: &'a BTreeMap<String, u64>,
    pub(crate) nearby_by_place: &'a BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) land_by_place: &'a BTreeMap<String, ck_economy::LandCounts>,
    pub(crate) trade_by_place: &'a BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    pub(crate) degree_hours: &'a BTreeMap<String, u64>,
    pub(crate) latitudes: &'a BTreeMap<String, i32>,
}

/// The economy's step of one day, the one call the game's daily system and the year witness both make. `floors` are the characters' (the
/// witness has none).
///
/// # Errors
/// The economy's data error, as a message.
pub(crate) fn run_economy_day(
    rules: &Rules,
    economy: &mut ck_economy::EconomyState,
    date: Date,
    floors: &BTreeMap<(String, usize), u64>,
    inputs: &DayInputs<'_>,
) -> Result<ck_economy::ProductionLedger, String> {
    ck_economy::run_daily_economy_with_climate(
        rules,
        economy,
        date,
        inputs.quality_by_place,
        inputs.shelter_by_place,
        inputs.nearby_by_place,
        floors,
        inputs.land_by_place,
        inputs.trade_by_place,
        inputs.degree_hours,
        inputs.latitudes,
    )
    .map_err(|error| error.to_string())
}

#[expect(
    clippy::too_many_arguments,
    reason = "the rules and each place table the daily pass reads, the place names and the storage handle"
)]
pub(super) fn register_economy_callback_with_context(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    quality_by_place: BTreeMap<String, ck_economy::FarmlandQuality>,
    land_by_place: BTreeMap<String, ck_economy::LandCounts>,
    shelter_by_place: BTreeMap<String, u64>,
    nearby_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    reach_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    trade_by_place: BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: BTreeMap<String, String>,
    weather: Option<Arc<WeatherData>>,
    characters_io: Option<crate::game::character_storage::Handle>,
) {
    register_supper(
        scheduler,
        Arc::clone(&rules),
        weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes),
        &None,
    );
    let mut archive_cache = ArchiveCache::default();
    scheduler
        .register_with_streams(
            "economy.daily",
            Cadence::Daily { hour: ECONOMY_HOUR },
            &[CHARACTER_STREAM],
            move |state, tick| {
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
                // The characters' draws are keyed by this tick's draw of the system's own stream: deterministic under the master
                // seed, and drawn once for all three phases of the day.
                let seed = tick.stream(CHARACTER_STREAM)?.draw();
                for place in &mut state.economy.places {
                    for pop in &mut place.pops {
                        pop.demography
                            .prepare_month(tick.date().year, tick.date().month);
                    }
                }
                // Phase A, before the economy's step: the certain deaths and, on the 1st, the monthly mortality and the
                // deliveries. What it commits stays committed whatever the economy's step does next (CK-364 §4).
                let before = run_pre_economy_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &place_names,
                    characters_io.as_ref(),
                    &mut archive_cache,
                );
                let mut floors = BTreeMap::new();
                for character in state.characters.iter() {
                    *floors
                        .entry((character.pop.place.clone(), character.pop.slot as usize))
                        .or_insert(0_u64) += 1;
                }
                let _food_ledger = run_economy_day(
                    &rules,
                    &mut state.economy,
                    tick.date(),
                    &floors,
                    &DayInputs {
                        quality_by_place: &quality_by_place,
                        shelter_by_place: &shelter_by_place,
                        nearby_by_place: &nearby_by_place,
                        land_by_place: &land_by_place,
                        trade_by_place: &trade_by_place,
                        degree_hours: &degree_hours,
                        latitudes: &weather
                            .as_deref()
                            .map_or_else(BTreeMap::new, WeatherData::latitudes),
                    },
                )
                .map_err(io::Error::other)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
                state
                    .characters
                    .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
                    .map_err(io::Error::other)?;
                state
                    .characters
                    .run_named_rickets(&state.economy, &rules.food_energy, seed, tick.time())
                    .map_err(io::Error::other)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
                // Phase C, after the economy's step. A failure of phase A is returned once both have run.
                let after = run_character_passes_cached(
                    &rules,
                    state,
                    tick.time(),
                    seed,
                    &reach_by_place,
                    &place_names,
                    characters_io.as_ref(),
                    &mut archive_cache,
                );
                before.and(after)
            },
        )
        .expect("the economy system name is unique");
}

// Supper is a daily system; daily systems run before the hour's work and travel.
pub(super) fn register_supper(
    scheduler: &mut Scheduler<GameState>,
    rules: Arc<Rules>,
    latitudes: BTreeMap<String, i32>,
    phases: &Phases,
) {
    let phases = phases.clone();
    scheduler
        .register(
            "economy.supper",
            Cadence::Daily { hour: 18 },
            move |state, tick| {
                let _phase = within(&phases, Phase::SupperEconomy);
                // Household, pack and named effects are one transaction.
                let mut economy = state.economy.clone();
                let mut characters = state.characters.clone();
                ck_economy::validate_supper_state_at(&rules, &economy, tick.time().hours())
                    .map_err(io::Error::other)?;
                let (ledger, _) = ck_economy::run_supper_staged(
                    &rules,
                    &mut economy,
                    &state.economy.places,
                    tick.date(),
                    &latitudes,
                )
                .map_err(io::Error::other)?;
                let weights = within(&phases, Phase::SupperCharacters);
                characters
                    .run_supper_weights(
                        tick.time(),
                        &rules.genetics,
                        &rules.lifecycle.nutrition,
                        &rules.food_energy,
                        &ledger.cell_energy,
                        &rules.body,
                        &economy,
                    )
                    .map_err(io::Error::other)?;
                drop(weights);
                state.economy = economy;
                state.characters = characters;
                Ok(())
            },
        )
        .expect("economy supper name is unique");
}
