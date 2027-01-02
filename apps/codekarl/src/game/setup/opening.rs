//! Opening disease seeding, figure loading and initial character population cells.

use std::{collections::BTreeMap, path::Path};

use ck_economy::Rules;
use ck_log::Level;
use ck_sim::GameTime;

use super::{marriage_reach, open_archive, open_logs, place_names};
use crate::game::{economy, hashes};

pub(crate) fn seed_disease_opening(
    rules: &Rules,
    scenario: &ck_map::Scenario,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    seed: u64,
    start: GameTime,
) -> Result<(), String> {
    let land = economy::land_counts(scenario, rules)?;
    let ports: BTreeMap<&str, bool> = scenario
        .locations
        .iter()
        .zip(land)
        .map(|(location, land)| (location.id.as_str(), land.sea > 0))
        .collect();
    seed_disease_with_ports(rules, &ports, economy, characters, seed, start)
}

pub(crate) fn seed_disease_with_ports(
    rules: &Rules,
    ports: &BTreeMap<&str, bool>,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    seed: u64,
    start: GameTime,
) -> Result<(), String> {
    let census = characters
        .population_census(start)
        .map_err(|e| e.to_string())?;
    for place in &mut economy.places {
        let mut anonymous = Vec::with_capacity(place.pops.len());
        let mut total = 0_u64;
        for (slot, pop) in place.pops.iter().enumerate() {
            let locator = ck_characters::PopLocator {
                place: place.id.clone(),
                slot: u32::try_from(slot).map_err(|e| e.to_string())?,
            };
            let empty = ck_economy::population::Population::default();
            let named = census.get(&locator).unwrap_or(&empty);
            anonymous.push(
                pop.cells.without(named).ok_or_else(|| {
                    format!("{} pop {slot}: named census exceeds cells", place.id)
                })?,
            );
            total = total
                .checked_add(pop.workers)
                .and_then(|n| n.checked_add(pop.dependents))
                .ok_or("opening population overflow")?;
        }
        let mut stream = ck_sim::Stream::new(seed, format!("disease.opening.{}", place.id), start);
        let states = ck_economy::disease::seed_place(
            &rules.diseases.disease,
            &anonymous,
            &mut stream,
            total > 1000 || ports.get(place.id.as_str()).copied().unwrap_or(false),
        )?;
        for (pop, disease_state) in place.pops.iter_mut().zip(states) {
            pop.disease_state = disease_state;
        }
        let alleles = place
            .pops
            .iter()
            .map(|pop| {
                pop.genetics
                    .carrier
                    .get("phenylketonuria")
                    .copied()
                    .ok_or_else(|| format!("{}: missing PKU allele", place.id))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let pku_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mark_draw = u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        let mut conditions =
            ck_economy::condition_seed::seed_pku(&anonymous, &alleles, pku_draw, mark_draw)
                .ok_or_else(|| format!("{}: invalid opening PKU memberships", place.id))?;
        let draws = rules
            .diseases
            .environmental
            .iter()
            .map(|_| {
                u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        ck_economy::condition_seed::seed_environmental(
            &anonymous,
            &rules.diseases.environmental,
            &draws,
            &mut conditions,
        )
        .ok_or_else(|| format!("{}: invalid opening environmental memberships", place.id))?;
        seed_inherited_opening(rules, place, &anonymous, &mut stream, &mut conditions)?;
        ck_economy::condition_seed::seed_food_conditions(&anonymous, &mut conditions)
            .ok_or_else(|| format!("{}: invalid food condition memberships", place.id))?;
        for (pop, conditions) in place.pops.iter_mut().zip(conditions) {
            let pku = conditions
                .ids()
                .binary_search_by(|id| id.as_str().cmp("pku_mark"))
                .map_err(|_| "missing opening PKU condition")?;
            let marks = |index| -> Result<u64, String> {
                let counts = conditions
                    .cell(index)
                    .and_then(|cell| cell.states().nth(pku))
                    .ok_or("missing opening PKU states")?;
                counts[1]
                    .checked_add(counts[2])
                    .ok_or_else(|| "opening marks overflow".into())
            };
            pop.cells.men.marked_infants = marks(0)?;
            pop.cells.women.marked_infants = marks(1)?;
            pop.cells.men.marked_children = marks(2)?;
            pop.cells.women.marked_children = marks(3)?;
            pop.condition_states = Some(conditions);
        }
    }
    Ok(())
}

fn seed_inherited_opening(
    rules: &Rules,
    place: &ck_economy::PlaceState,
    anonymous: &[ck_economy::population::Population],
    stream: &mut ck_sim::Stream,
    conditions: &mut [ck_economy::conditions::ConditionStates],
) -> Result<(), String> {
    let genetic_alleles = place
        .pops
        .iter()
        .map(|pop| pop.genetics.carrier.clone())
        .collect::<Vec<_>>();
    let genetic_draws = (0..7)
        .map(|_| {
            u32::try_from(stream.below(1_000_000).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    ck_economy::condition_seed::seed_genetic(
        anonymous,
        &genetic_alleles,
        &genetic_draws[..5],
        &mut *conditions,
    )
    .ok_or_else(|| format!("{}: invalid opening inherited memberships", place.id))?;
    ck_economy::condition_seed::seed_haemochromatosis(
        anonymous,
        &genetic_alleles,
        rules.diseases.haemochromatosis_onset_ppm_year,
        genetic_draws[5],
        genetic_draws[6],
        &mut *conditions,
    )
    .ok_or_else(|| format!("{}: invalid opening haemochromatosis memberships", place.id))?;
    Ok(())
}

/// The characters of a new game (CK-370): a scenario that ships its real figures (the research and load files [`hashes::figure_files`] names) starts with them, their families, the slots' people and the fifteen years of the burn-in, on its economy: the safety net may
/// raise a pop's dependents, which the start log reports. Any other scenario starts with none.
///
/// # Errors
/// A figures file that cannot be read or does not load, or a refusal of the start: the game does not start.
#[expect(
    clippy::too_many_arguments,
    reason = "the scenario's directory and map, the rules, the economy to start on, where the storage is, the seed, the day and the log"
)]
pub(in crate::game) fn new_game_characters(
    directory: &Path,
    scenario: &ck_map::Scenario,
    rules: Option<&Rules>,
    economy: &mut ck_economy::EconomyState,
    storage: &Path,
    seed: u64,
    start: GameTime,
    log: &mut dyn FnMut(Level, String),
) -> Result<(ck_characters::CharacterStore, ck_economy::NamedPeople), String> {
    let figures = hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?;
    let Some([research, load, houses]) = figures else {
        let characters = ck_characters::CharacterStore::default();
        let named = match rules {
            Some(rules) => initialize_character_cells(rules, economy, &characters, start, log)?,
            None => ck_economy::NamedPeople::new(),
        };
        return Ok((characters, named));
    };
    let rules = rules.ok_or_else(|| {
        format!(
            "[game] scenario `{}` starts with its real figures and needs the shared rules (`game/economy.toml`)",
            scenario.id
        )
    })?;
    let read = |path: &Path| {
        std::fs::read_to_string(path)
            .map_err(|error| format!("[game] cannot read {}: {error}", path.display()))
    };
    let houses = read(&houses)?;
    let data = ck_characters::figures::FigureData::parse(&read(&research)?, &read(&load)?)
        .and_then(|data| data.with_houses(&houses))
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    let names = place_names(scenario);
    // Every place is within reach of every other at the start: the relatives of clergy are placed at the nearest place that has a pop for
    // them, however far (CK-370 §3 step 2), and the slots still apply their own reach.
    let reach = marriage_reach(scenario, u64::MAX);
    let mut archive = open_archive(storage);
    let mut logs = open_logs(storage);
    let ledger = ck_characters::Ledger::with_nearby(economy, &reach)
        .with_place_names(&names)
        .with_economy_rules(rules, &ck_economy::CarriedAssets)
        .with_start_safety_net();
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &ledger,
        archive: &mut archive,
        logs: &mut logs,
    };
    let mut characters = ck_characters::CharacterStore::default();
    let report = characters
        .start_768(&mut world, &data, start)
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    logs.finish_scope()
        .map_err(|error| format!("[game] scenario `{}`: {error}", scenario.id))?;
    for line in report.lines() {
        log(Level::Info, line);
    }
    let people = initialize_character_cells(rules, economy, &characters, start, log)?;
    characters.mark_opening_population_cells(start);
    Ok((characters, people))
}

/// Split every household into its cells of age and sex with its named people in them, and release the staff that cannot be anonymous.
/// Returns the named people by place and slot.
pub(crate) fn initialize_character_cells(
    rules: &Rules,
    economy: &mut ck_economy::EconomyState,
    characters: &ck_characters::CharacterStore,
    start: GameTime,
    log: &mut dyn FnMut(Level, String),
) -> Result<ck_economy::NamedPeople, String> {
    let mut named = ck_economy::NamedPeople::new();
    let character_cells = characters
        .population_census(start)
        .map_err(|error| format!("[game] character cell: {error}"))?;
    for place in &mut economy.places {
        for slot in 0..place.pops.len() {
            let pop = &mut place.pops[slot];
            let empty = ck_economy::population::Population::default();
            let people = character_cells
                .get(&ck_characters::PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot)
                        .map_err(|_| "[game] pop slot exceeds u32".to_owned())?,
                })
                .unwrap_or(&empty);
            if people.workers() > pop.workers || people.dependents() > pop.dependents {
                let extra = people
                    .workers()
                    .saturating_sub(pop.workers)
                    .checked_add(people.dependents().saturating_sub(pop.dependents))
                    .ok_or_else(|| "[game] character population overflow".to_owned())?;
                log(
                    Level::Info,
                    format!(
                        "characters stages: pop {}/{} raised by {} for its characters",
                        place.id, slot, extra
                    ),
                );
            }
            pop.cells = ck_economy::population::Population::opening_with_named(
                pop.workers,
                pop.dependents,
                pop.kind == "clergy",
                people,
            )
            .ok_or_else(|| "[game] character population overflow".to_owned())?;
            pop.workers = pop.cells.workers();
            pop.dependents = pop.cells.dependents();
            ck_economy::reconcile_named_staff(rules, place, slot, people)
                .map_err(|error| format!("[game] opening staff: {error}"))?;
            named
                .entry(place.id.clone())
                .or_default()
                .push(people.clone());
        }
    }
    economy
        .finish_provisional_opening()
        .map_err(|error| error.to_string())?;
    let date = start
        .date()
        .map_err(|error| format!("[game] opening date: {error}"))?;
    ck_economy::security::sample_world(rules, economy, (date.year, date.month), &BTreeMap::new())
        .map_err(|error| format!("[game] opening security: {error}"))?;
    Ok(named)
}

/// The house names of the scenario (`houses.toml`, CK-375), for a new game and a loaded one alike: a scenario that ships no figures has none.
///
/// # Errors
/// A figure file that is missing, or a houses file that cannot be read or does not load.
pub(super) fn load_houses(directory: &Path) -> Result<ck_characters::figures::Houses, String> {
    let Some([_, _, path]) =
        hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?
    else {
        return Ok(ck_characters::figures::Houses::default());
    };
    let text = std::fs::read_to_string(&path)
        .map_err(|error| format!("[game] cannot read {}: {error}", path.display()))?;
    ck_characters::figures::Houses::parse(&text).map_err(|error| format!("[game] {error}"))
}

/// The place of each slot of the scenario's load file by the slot's key (CK-375): empty for a scenario that ships no figures.
///
/// # Errors
/// A figure file that is missing or does not load.
pub(super) fn load_slot_locations(directory: &Path) -> Result<BTreeMap<String, String>, String> {
    let Some([_, load, _]) =
        hashes::figure_files(directory).map_err(|error| format!("[game] {error}"))?
    else {
        return Ok(BTreeMap::new());
    };
    let text = std::fs::read_to_string(&load)
        .map_err(|error| format!("[game] cannot read {}: {error}", load.display()))?;
    ck_characters::figures::slot_locations(&text).map_err(|error| format!("[game] {error}"))
}
