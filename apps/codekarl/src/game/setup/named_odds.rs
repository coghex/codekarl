//! Hourly named mortality, prepared against immutable place snapshots.

use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use ck_characters::{Character, CharacterStore, cycle::HourlyDeathOdds, mortality};
use ck_economy::{PlaceState, Rules, population::Population};
use ck_sim::{Date, GameTime, exact_ratio::ExactRatio};
use rayon::prelude::{IntoParallelIterator, ParallelIterator};

type OddsError = Box<dyn std::error::Error + Send + Sync>;
type Group<'a> = (&'a str, Vec<(usize, &'a Character)>);
type OddsRow = (usize, u64, Vec<(String, ExactRatio)>);
type GroupResult = Result<Vec<OddsRow>, (usize, OddsError)>;

pub(super) fn prepare(
    rules: &Rules,
    characters: &CharacterStore,
    places: &[PlaceState],
    census: &BTreeMap<String, Vec<Population>>,
    temperatures: &BTreeMap<String, i64>,
    when: GameTime,
    seed: u64,
) -> Result<HourlyDeathOdds, OddsError> {
    // CharacterStore itself stays on the caller. Retain the global traversal
    // ordinal even when a person's place has no matching snapshot.
    let mut groups = HashMap::<&str, Vec<(usize, &Character)>>::with_capacity(places.len());
    for (ordinal, person) in characters.iter().enumerate() {
        groups
            .entry(person.pop.place.as_str())
            .or_default()
            .push((ordinal, person));
    }
    let count: usize = groups.values().map(Vec::len).sum();
    let places = super::first_places_by_id(places);
    let rules_bound = mortality::HourlyRulesBound::new(rules);
    let today = when.date().ok();
    let groups: Vec<_> = groups.into_iter().collect();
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
    // Join all groups, then preserve the first failure of the original walk.
    // On success put every owned row in its original insertion position.
    let mut earliest: Option<(usize, OddsError)> = None;
    let mut ordered: Vec<_> = (0..count).map(|_| None).collect();
    for result in results {
        match result {
            Ok(rows) => {
                for (ordinal, id, chances) in rows {
                    ordered[ordinal] = Some((id, chances));
                }
            }
            Err((ordinal, error)) => {
                if earliest.as_ref().is_none_or(|(first, _)| ordinal < *first) {
                    earliest = Some((ordinal, error));
                }
            }
        }
    }
    if let Some((_, error)) = earliest {
        return Err(error);
    }
    let mut odds = HourlyDeathOdds::new();
    for row in ordered {
        let (id, chances) = row.expect("every live character has one odds row");
        odds.insert(id, chances);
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
    // A missing per-place input would fail at this group's first person.
    let first = people[0].0;
    let missing = |message| (first, io::Error::other(message).into());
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
    for (ordinal, person) in people {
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
            mortality::hourly_odds_cached(
                rules,
                place,
                place_census,
                person,
                when,
                temperature,
                None,
                &mut rates,
            )
            .map_err(|error| (ordinal, Box::new(error) as OddsError))?
        };
        rows.push((ordinal, person.id, chances));
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "named_odds_tests.rs"]
mod tests;
