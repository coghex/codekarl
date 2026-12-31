//! Hourly named mortality, prepared against immutable place snapshots.

use std::{collections::BTreeMap, io};

use ck_characters::{Character, CharacterStore, cycle::HourlyDeathOdds, mortality};
use ck_economy::{PlaceState, Rules, population::Population};
use ck_sim::{Date, GameTime, exact_ratio::ExactRatio};
use rayon::prelude::{IntoParallelIterator, ParallelIterator};

type OddsError = Box<dyn std::error::Error + Send + Sync>;
type Group<'a> = (&'a str, Vec<&'a Character>);
type OddsRow = (u64, Vec<(String, ExactRatio)>);
type GroupResult = Result<Vec<OddsRow>, (u64, OddsError)>;

pub(super) fn prepare(
    rules: &Rules,
    characters: &CharacterStore,
    places: &[PlaceState],
    census: &BTreeMap<String, Vec<Population>>,
    temperatures: &BTreeMap<String, i64>,
    when: GameTime,
    seed: u64,
) -> Result<HourlyDeathOdds, OddsError> {
    // CharacterStore::live is ordered by ascending character ID, so `person.id` preserves
    // the exact canonical traversal order for earliest-error selection without an ordinal map.
    let groups = characters.live_groups_by_pop_place();
    let places = super::first_places_by_id(places);
    let rules_bound = mortality::HourlyRulesBound::new(rules);
    let today = when.date().ok();
    let calculate = |group| {
        prepare_group(
            rules,
            &rules_bound,
            today,
            &places,
            census,
            temperatures,
            when,
            seed,
            group,
        )
    };
    let results: Vec<_> = if groups.len() <= 1 {
        groups.into_iter().map(calculate).collect()
    } else {
        groups.into_par_iter().map(calculate).collect()
    };
    // Join all groups, preserving the earliest failure in ascending character-ID order.
    let mut earliest: Option<(u64, OddsError)> = None;
    let mut odds = HourlyDeathOdds::new();
    for result in results {
        match result {
            Ok(rows) => {
                if earliest.is_none() {
                    for (id, chances) in rows {
                        odds.insert(id, chances);
                    }
                }
            }
            Err((id, error)) => {
                if earliest.as_ref().is_none_or(|(first, _)| id < *first) {
                    earliest = Some((id, error));
                }
            }
        }
    }
    if let Some((_, error)) = earliest {
        return Err(error);
    }
    Ok(odds)
}

#[expect(
    clippy::too_many_arguments,
    reason = "Precomputed hourly rules bound and decoded date are shared read-only across place groups."
)]
fn prepare_group(
    rules: &Rules,
    rules_bound: &mortality::HourlyRulesBound,
    today: Option<Date>,
    places: &BTreeMap<&str, &PlaceState>,
    census: &BTreeMap<String, Vec<Population>>,
    temperatures: &BTreeMap<String, i64>,
    when: GameTime,
    seed: u64,
    (key, people): Group<'_>,
) -> GroupResult {
    // A missing per-place input fails at this group's lowest character ID.
    let Some(first_id) = people.iter().map(|p| p.id).min() else {
        return Ok(Vec::new());
    };
    let missing = |message| (first_id, io::Error::other(message).into());
    let place = places
        .get(key)
        .copied()
        .ok_or_else(|| missing("named character's place is missing"))?;
    let place_census = census
        .get(&place.id)
        .ok_or_else(|| missing("named census is missing"))?;
    let temperature = *temperatures
        .get(&place.id)
        .ok_or_else(|| missing("temperature is missing"))?;
    let mut rates =
        mortality::PopulationRates::with_rules_bound(rules, rules_bound, temperature, when, today);
    let mut rows = Vec::with_capacity(people.len());
    let mut earliest_error: Option<(u64, OddsError)> = None;
    for person in people {
        let chances = if mortality::provably_misses(
            rules,
            place,
            place_census,
            person,
            when,
            temperature,
            seed,
            &mut rates,
        ) {
            Vec::new()
        } else {
            match mortality::hourly_odds_cached(
                rules,
                place,
                place_census,
                person,
                when,
                temperature,
                None,
                &mut rates,
            ) {
                Ok(chances) => chances,
                Err(error) => {
                    if earliest_error
                        .as_ref()
                        .is_none_or(|(first, _)| person.id < *first)
                    {
                        earliest_error = Some((person.id, Box::new(error) as OddsError));
                    }
                    continue;
                }
            }
        };
        rows.push((person.id, chances));
    }
    if let Some(error) = earliest_error {
        return Err(error);
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "named_odds_tests.rs"]
mod tests;
