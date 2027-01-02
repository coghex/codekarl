//! Daily and hourly named-character passes and census helpers.

use std::{collections::BTreeMap, io};

use ck_economy::Rules;
use ck_sim::GameTime;

use super::{ArchiveCache, DeferredArchive, DeferredLog, open_logs};
use crate::game::{
    GameState,
    phases::{Phase, Phases, within},
};

/// The name of the economy system's stream the character events' seed comes from.
pub(super) const CHARACTER_STREAM: &str = "characters.events";

/// Run named age crossings and deliveries before the economy's daily step.
///
/// With no characters, or without a storage handle (the unit fixtures that exercise only the shell), nothing is opened and nothing
/// happens: a death needs the archive.
#[cfg(test)]
pub(crate) fn run_pre_economy_passes(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    _shelter_by_place: &BTreeMap<String, u64>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&crate::game::character_storage::Handle>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_pre_economy_passes_cached(
        rules,
        state,
        tick,
        seed,
        place_names,
        storage,
        &mut ArchiveCache::default(),
    )
}

pub(super) fn run_pre_economy_passes_cached(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    place_names: &BTreeMap<String, String>,
    storage: Option<&crate::game::character_storage::Handle>,
    archive_cache: &mut ArchiveCache,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(path) = storage.and_then(|cell| cell.lock().ok()?.clone()) else {
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    state.characters.fix_seed(seed);
    let mut archive = archive_cache.open(&path);
    let mut logs = open_logs(&path);
    let ledger = ck_characters::Ledger::new(&mut state.economy)
        .with_economy_rules(rules, &ck_economy::CarriedAssets)
        .with_place_names(place_names);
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
    // A character promoted to the full tier has its passions backfilled first, before the day's deaths or anything else can consume or
    // change it (CK-368 §9); a failure keeps its saved window for the next pass and is returned after the pass has run.
    state.characters.begin_ancestry_scope();
    let backfilled = state.characters.backfill_promotions(&mut world, tick);
    let ages = state
        .characters
        .run_named_age_crossings(world.populations, tick);
    let deliveries = state.characters.run_named_deliveries(&mut world, tick);
    state.characters.end_ancestry_scope();
    ages?;
    deliveries?;
    backfilled?;
    logs.finish_scope()?;
    Ok(())
}

/// Build the named census in the same place and pop order as the economy.
pub(super) fn named_census_rows(
    state: &GameState,
    when: GameTime,
) -> Result<
    BTreeMap<String, Vec<ck_economy::population::Population>>,
    Box<dyn std::error::Error + Send + Sync>,
> {
    let census = state.characters.population_census(when)?;
    let mut by_place = BTreeMap::new();
    for place in &state.economy.places {
        if let Some(last) = place.pops.len().checked_sub(1) {
            u32::try_from(last).map_err(io::Error::other)?;
        }
        by_place.insert(
            place.id.clone(),
            vec![ck_economy::population::Population::default(); place.pops.len()],
        );
    }
    for (locator, population) in census {
        if let Some(rows) = by_place.get_mut(&locator.place)
            && let Ok(slot) = usize::try_from(locator.slot)
            && let Some(entry) = rows.get_mut(slot)
        {
            *entry = population;
        }
    }
    Ok(by_place)
}

/// The census the hour's systems read, as a phase of its own (CK-647).
pub(super) fn watched_census_rows(
    state: &GameState,
    when: GameTime,
    phases: &Phases,
) -> Result<
    BTreeMap<String, Vec<ck_economy::population::Population>>,
    Box<dyn std::error::Error + Send + Sync>,
> {
    let _phase = within(phases, Phase::Census);
    named_census_rows(state, when)
}

// Preserve the first match used by the old linear lookup, even for duplicate IDs.
pub(super) fn first_places_by_id(
    places: &[ck_economy::PlaceState],
) -> BTreeMap<&str, &ck_economy::PlaceState> {
    let mut result = BTreeMap::new();
    for place in places {
        result.entry(place.id.as_str()).or_insert(place);
    }
    result
}

/// Named deaths and deliveries, first in the hour's demographic order.
#[expect(
    clippy::too_many_arguments,
    reason = "the hour needs its rules, state, time, seed, place data, storage and observer"
)]
pub(crate) fn run_named_hour(
    rules: &Rules,
    state: &mut GameState,
    when: GameTime,
    seed: u64,
    temperatures: &BTreeMap<String, i64>,
    names: &BTreeMap<String, String>,
    storage: Option<&crate::game::character_storage::Handle>,
    phases: &Phases,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _phase = within(phases, Phase::NamedHour);
    let Some(path) = storage.and_then(|cell| cell.lock().ok()?.clone()) else {
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    let date = when.date()?;
    ck_economy::place_hour::prepare_counters(&mut state.economy, date);
    let census = watched_census_rows(state, when, phases)?;
    let odds = super::named_odds::prepare(
        rules,
        &state.characters,
        &state.economy.places,
        &census,
        temperatures,
        when,
        seed,
    )?;
    let mut archive = DeferredArchive::new(&path);
    let mut logs = DeferredLog::new(&path);
    let populations = ck_characters::Ledger::new(&mut state.economy)
        .with_economy_rules(rules, &ck_economy::CarriedAssets)
        .with_place_names(names);
    let mut world = ck_characters::World {
        rules: &rules.events,
        personality: &rules.personality,
        genetics: &rules.genetics,
        lifecycle: &rules.lifecycle,
        seed,
        populations: &populations,
        archive: &mut archive,
        logs: &mut logs,
    };
    state.characters.begin_ancestry_scope();
    let backfill = state.characters.backfill_promotions(&mut world, when);
    let deaths = state.characters.run_hourly_deaths(&mut world, when, &odds);
    let births = state.characters.run_named_deliveries(&mut world, when);
    state.characters.end_ancestry_scope();
    backfill.and(deaths).and(births)?;
    logs.finish_scope()?;
    Ok(())
}

/// The character passes of CK-362 and CK-363 and the conceptions of CK-364 (phase C of a day), run inside the economy's daily system
/// after that day's economy work: on the 1st the monthly stress recovery, then the birthday pass (humour drift, standing fade, the yearly
/// events, craft rise, skills, precedence, coming of age, the marriage wish and the strand rolls and passions of CK-368) and, on the 1st, the monthly precedence check and the conceptions. They
/// are not separate systems, and an economy error never reaches them. A life-log or archive failure after a committed change is
/// returned here, as the economy's errors are.
///
/// With no characters nothing is opened. Without a storage handle (the unit fixtures that exercise only the shell) the pass is
/// slice 3's: drift and fade, which needs neither the archive nor the logs.
#[cfg(test)]
pub(crate) fn run_character_passes(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    reach_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&crate::game::character_storage::Handle>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    run_character_passes_cached(
        rules,
        state,
        tick,
        seed,
        reach_by_place,
        place_names,
        storage,
        &mut ArchiveCache::default(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the pass needs its rules, state, time, place data, storage and archive cache"
)]
pub(super) fn run_character_passes_cached(
    rules: &Rules,
    state: &mut GameState,
    tick: GameTime,
    seed: u64,
    reach_by_place: &BTreeMap<String, Vec<ck_economy::NearbyPlace>>,
    place_names: &BTreeMap<String, String>,
    storage: Option<&crate::game::character_storage::Handle>,
    archive_cache: &mut ArchiveCache,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let first = tick.date()?.day == 1;
    state.characters.fix_seed(seed);
    if first {
        state.characters.monthly_recovery(&rules.personality)?;
    }
    let path = storage.and_then(|cell| cell.lock().ok()?.clone());
    let Some(path) = path else {
        state.characters.birthday_pass(&rules.personality, tick)?;
        return Ok(());
    };
    if state.characters.iter().next().is_none() {
        return Ok(());
    }
    // A storage that cannot be opened must not stop the character state from updating: the archive append is the prerequisite of a
    // death (an unavailable archive refuses it), and a life-log line is output (an unavailable log reports each line it cannot write).
    let mut archive = archive_cache.open(&path);
    let mut logs = open_logs(&path);
    let ledger = ck_characters::Ledger::with_nearby(&mut state.economy, reach_by_place)
        .with_economy_rules(rules, &ck_economy::CarriedAssets)
        .with_place_names(place_names);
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
    // The birth-day samples of the day's newborns, after the economy's step (CK-367 §2), then the birthdays.
    state.characters.begin_ancestry_scope();
    let samples = state.characters.run_birth_samples(&mut world, tick);
    // On 1 January the closed year's bonds are resolved, once, before the day's birthdays (CK-368 §4).
    let new_year = state.characters.run_new_year(&mut world, tick);
    let birthdays = state.characters.run_birthdays(&mut world, tick);
    // On the 1st: the monthly precedence check and the conceptions.
    let (monthly, conceptions) = if first {
        (
            state.characters.monthly_precedence(&mut world, tick),
            state.characters.run_conceptions(&mut world, tick),
        )
    } else {
        (Ok(()), Ok(()))
    };
    state.characters.end_ancestry_scope();
    // All ran whatever the first reported; the first failure is the one returned.
    samples
        .and(new_year)
        .and(birthdays)
        .and(monthly)
        .and(conceptions)?;
    logs.finish_scope()?;
    Ok(())
}
