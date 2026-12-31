//! Independent serial mortality oracle and `run_named_hour` failure boundary.

use super::*;
use ck_characters::{GeneticRecord, PersonalityRecord, PopLocator, Sex, UNKNOWN};
use ck_economy::deaths::{DayPlan, Ledger};
use ck_sim::{Canonical, Date};

fn serial_odds(
    rules: &Rules,
    characters: &CharacterStore,
    places: &[PlaceState],
    census: &BTreeMap<String, Vec<Population>>,
    temperatures: &BTreeMap<String, i64>,
    when: GameTime,
    seed: u64,
) -> Result<HourlyDeathOdds, OddsError> {
    let mut odds = HourlyDeathOdds::new();
    let mut population_rates = BTreeMap::<String, mortality::PopulationRates>::new();
    for person in characters.iter() {
        let place = places
            .iter()
            .find(|place| place.id == person.pop.place)
            .ok_or_else(|| io::Error::other("named character's place is missing"))?;
        let place_census = census
            .get(&place.id)
            .ok_or_else(|| io::Error::other("named census is missing"))?;
        let temperature = *temperatures
            .get(&place.id)
            .ok_or_else(|| io::Error::other("temperature is missing"))?;
        let rates = population_rates.entry(place.id.clone()).or_default();
        let chances = if mortality::provably_misses(
            rules,
            place,
            place_census,
            person,
            when,
            temperature,
            seed,
            rates,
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
                rates,
            )?
        };
        odds.insert(person.id, chances);
    }
    Ok(odds)
}

fn day(hour: u8) -> GameTime {
    GameTime::from_date(Date {
        year: 768,
        month: 10,
        day: 9,
        hour,
    })
    .unwrap()
}

fn person(id: u64, place: &str, slot: u32) -> Character {
    let mut genetics = GeneticRecord::default();
    genetics.value.fill(10_000);
    genetics.value[0] = 170_000;
    genetics.value[1] = 70_000;
    let mut c = Character {
        id,
        name: format!("Person {id}"),
        sex: Sex::Male,
        birth: GameTime::from_date(Date {
            year: 730,
            month: 1,
            day: 1,
            hour: 0,
        })
        .unwrap(),
        death: None,
        pop: PopLocator {
            place: place.into(),
            slot,
        },
        father: UNKNOWN,
        mother: UNKNOWN,
        spouses: Vec::new(),
        children: Vec::new(),
        office: None,
        full_until: None,
        genetics: Box::new(genetics),
        personality: PersonalityRecord::default(),
        life: Box::default(),
        ties: Box::default(),
    };
    c.life.weight = 70_000;
    c
}

fn store_of(records: Vec<Character>) -> CharacterStore {
    let next = records.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    let live: BTreeMap<u64, Character> = records.into_iter().map(|c| (c.id, c)).collect();
    let mut bytes = Vec::new();
    next.encode(&mut bytes).unwrap();
    live.encode(&mut bytes).unwrap();
    0_u64.encode(&mut bytes).unwrap();
    0_u64.encode(&mut bytes).unwrap();
    Option::<GameTime>::None.encode(&mut bytes).unwrap();
    BTreeMap::<String, String>::new()
        .encode(&mut bytes)
        .unwrap();
    CharacterStore::from_bytes(&bytes).unwrap()
}

fn adults(count: u64) -> Population {
    let mut cells = Population::default();
    cells.men.adults = count;
    cells
}

fn place(rules: &Rules, key: &str, counts: &[u64]) -> PlaceState {
    let mut place = ck_economy::fixtures::place(rules, counts.len());
    place.id = key.into();
    for (pop, &count) in place.pops.iter_mut().zip(counts) {
        pop.cells = adults(count);
        pop.workers = count;
        pop.dependents = 0;
    }
    ck_economy::place_death_plan::opening(rules, &mut place, 12).unwrap();
    place
}

fn set_population_rate(rules: &Rules, place: &mut PlaceState, slot: usize, amount: u64) -> String {
    let cause = rules
        .causes
        .cause
        .iter()
        .position(|row| row.category == "infectious")
        .unwrap();
    let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
    expected[cause] = ExactRatio::from(amount);
    place.pops[slot].death_plans.cells[4] =
        Some(DayPlan::new(Ledger::new(expected.len()), expected, &rules.causes).unwrap());
    rules.causes.cause[cause].id.clone()
}

fn hits(seed: u64, id: u64, when: GameTime) -> bool {
    ck_characters::character_stream(seed, id, "hourly.death", when).draw() < (1_u64 << 61)
}

fn compare_ok(
    rules: &Rules,
    store: &CharacterStore,
    places: &[PlaceState],
    census: &BTreeMap<String, Vec<Population>>,
    temperatures: &BTreeMap<String, i64>,
    when: GameTime,
    seed: u64,
) -> HourlyDeathOdds {
    let expected = serial_odds(rules, store, places, census, temperatures, when, seed).unwrap();
    let actual = prepare(rules, store, places, census, temperatures, when, seed).unwrap();
    assert_eq!(
        actual.keys().copied().collect::<Vec<_>>(),
        store.iter().map(|p| p.id).collect::<Vec<_>>()
    );
    assert_eq!(actual, expected);
    actual
}

#[test]
fn ck636_odds_match_serial_and_rebuild_for_changed_snapshot() {
    let rules = ck_economy::fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                // The first zeta slot is entirely named. Its first infectious
                // cause comes from the other live slot's anonymous pool.
                let mut places = vec![
                    place(&rules, "zeta", &[2, 10]),
                    place(&rules, "alpha", &[10]),
                    place(&rules, "zeta", &[]), // duplicate must never win
                ];
                // Use population rates above the fast-path eligibility limit (1/1000 per person)
                // so character 7 evaluates exact odds in both snapshots while character 42 in
                // alpha (zero disease) continues to exercise the conservative fast-path miss.
                let cause = set_population_rate(&rules, &mut places[0], 1, 10_000);
                let census = BTreeMap::from([
                    ("zeta".into(), vec![adults(2), adults(1)]),
                    ("alpha".into(), vec![adults(2)]),
                ]);
                let mut temperatures = BTreeMap::from([("zeta".into(), 140), ("alpha".into(), 90)]);
                let records = vec![
                    person(7, "zeta", 0),
                    person(42, "alpha", 0),
                    person(63, "zeta", 0),
                    person(91, "alpha", 0),
                    person(103, "zeta", 1),
                ];
                let seed = (0..4096)
                    .find(|&seed| {
                        hits(seed, 7, day(12)) && hits(seed, 7, day(13)) && !hits(seed, 42, day(12))
                    })
                    .unwrap();
                compare_ok(
                    &rules,
                    &store_of(vec![]),
                    &places,
                    &census,
                    &temperatures,
                    day(12),
                    seed,
                );
                let singleton = store_of(vec![
                    records[0].clone(),
                    records[2].clone(),
                    records[4].clone(),
                ]);
                compare_ok(
                    &rules,
                    &singleton,
                    &places,
                    &census,
                    &temperatures,
                    day(12),
                    seed,
                );
                let store = store_of(records);
                let before = compare_ok(
                    &rules,
                    &store,
                    &places,
                    &census,
                    &temperatures,
                    day(12),
                    seed,
                );
                assert!(
                    before[&42].is_empty(),
                    "a conservative miss must remain an empty vector"
                );
                let fallback = &before[&7].iter().find(|(key, _)| *key == cause).unwrap().1;
                assert!(
                    fallback > &ExactRatio::ZERO,
                    "the named-only cell uses the whole-place rate"
                );
                set_population_rate(&rules, &mut places[0], 1, 20_000);
                temperatures.insert("zeta".into(), 120);
                let after = compare_ok(
                    &rules,
                    &store,
                    &places,
                    &census,
                    &temperatures,
                    day(13),
                    seed,
                );
                let fallback_after = &after[&7].iter().find(|(key, _)| *key == cause).unwrap().1;
                assert_ne!(fallback_after, fallback);
                assert_ne!(before[&7], after[&7]);
            });
    }
}

fn assert_error(actual: &OddsError, expected: &OddsError) {
    if let Some(error) = expected.downcast_ref::<ck_characters::Error>() {
        assert_eq!(actual.downcast_ref::<ck_characters::Error>(), Some(error));
    } else {
        let expected = expected.downcast_ref::<io::Error>().unwrap();
        let actual = actual.downcast_ref::<io::Error>().unwrap();
        assert_eq!(actual.kind(), expected.kind());
        assert_eq!(actual.to_string(), expected.to_string());
    }
}

#[test]
fn ck636_errors_follow_live_ordinals_and_lookup_precedence() {
    let rules = ck_economy::fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let places = vec![place(&rules, "zeta", &[10]), place(&rules, "alpha", &[10])];
                let census = BTreeMap::from([
                    ("zeta".into(), vec![adults(1)]),
                    ("alpha".into(), vec![adults(1)]),
                ]);
                let temperatures = BTreeMap::from([("zeta".into(), 140)]);
                for invalid_first in [false, true] {
                    let records = vec![
                        person(7, "zeta", if invalid_first { 9 } else { 0 }),
                        person(42, "alpha", 0),
                        person(103, "zeta", if invalid_first { 0 } else { 9 }),
                    ];
                    let store = store_of(records);
                    let expected =
                        serial_odds(&rules, &store, &places, &census, &temperatures, day(12), 42)
                            .unwrap_err();
                    if invalid_first {
                        assert_eq!(
                            expected.downcast_ref::<ck_characters::Error>(),
                            Some(&ck_characters::Error::MissingPop)
                        );
                    } else {
                        assert_eq!(expected.to_string(), "temperature is missing");
                    }
                    let actual =
                        prepare(&rules, &store, &places, &census, &temperatures, day(12), 42)
                            .unwrap_err();
                    assert_error(&actual, &expected);
                }
                for (key, has_census, expected_message) in [
                    ("missing", false, "named character's place is missing"),
                    ("alpha", false, "named census is missing"),
                    ("alpha", true, "temperature is missing"),
                ] {
                    let mut supplied = BTreeMap::new();
                    if has_census {
                        supplied.insert(key.into(), vec![adults(1)]);
                    }
                    let store = store_of(vec![person(7, key, 0)]);
                    let expected = serial_odds(
                        &rules,
                        &store,
                        &places,
                        &supplied,
                        &temperatures,
                        day(12),
                        42,
                    )
                    .unwrap_err();
                    let actual = prepare(
                        &rules,
                        &store,
                        &places,
                        &supplied,
                        &temperatures,
                        day(12),
                        42,
                    )
                    .unwrap_err();
                    assert_eq!(expected.to_string(), expected_message);
                    assert_error(&actual, &expected);
                }
            });
    }
}

#[test]
fn within_place_reversed_slot_order_prefers_lower_character_id_error() {
    let rules = ck_economy::fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let places = vec![place(&rules, "zeta", &[10]), place(&rules, "alpha", &[10])];
                let census = BTreeMap::from([
                    ("zeta".into(), vec![adults(1)]),
                    ("alpha".into(), vec![adults(1)]),
                ]);
                let temperatures = BTreeMap::from([("zeta".into(), 140), ("alpha".into(), 140)]);
                let mut bad_birth = person(42, "zeta", 0);
                bad_birth.birth = GameTime::from_hours(u64::MAX);
                let solo_err = prepare(
                    &rules,
                    &store_of(vec![bad_birth.clone()]),
                    &places,
                    &census,
                    &temperatures,
                    day(12),
                    42,
                )
                .unwrap_err();
                assert_eq!(
                    solo_err.downcast_ref::<ck_characters::Error>(),
                    Some(&ck_characters::Error::Event)
                );
                // Exercise both the single-group serial path and the multi-group parallel path
                // (a second place "alpha" with a valid character forces `groups.len() > 1`).
                for records in [
                    vec![person(7, "zeta", 9), bad_birth.clone()],
                    vec![person(7, "zeta", 9), bad_birth, person(100, "alpha", 0)],
                ] {
                    let store = store_of(records);
                    let expected =
                        serial_odds(&rules, &store, &places, &census, &temperatures, day(12), 42)
                            .unwrap_err();
                    assert_eq!(
                        expected.downcast_ref::<ck_characters::Error>(),
                        Some(&ck_characters::Error::MissingPop)
                    );
                    let actual =
                        prepare(&rules, &store, &places, &census, &temperatures, day(12), 42)
                            .unwrap_err();
                    assert_error(&actual, &expected);
                }
            });
    }
}

#[test]
fn ck636_odds_error_keeps_counters_and_reaches_no_events_or_storage() {
    let rules = ck_economy::fixtures::shipped();
    for threads in [1, 8] {
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .build()
            .unwrap()
            .install(|| {
                let mut zeta = place(&rules, "zeta", &[10]);
                zeta.pops[0].demography.prepare_month(768, 9);
                zeta.pops[0].counters.current.deaths = 1;
                zeta.counters.current.deaths = 1;
                let mut state = crate::game::GameState {
                    economy: ck_economy::EconomyState {
                        places: vec![zeta, place(&rules, "alpha", &[10])],
                        ..ck_economy::EconomyState::default()
                    },
                    characters: store_of(vec![person(7, "zeta", 0), person(42, "alpha", 0)]),
                    ..crate::game::GameState::default()
                };
                let dir = crate::testing::Dir::new();
                let handle = std::sync::Arc::new(std::sync::Mutex::new(Some(dir.0.clone())));
                let mut expected = state.clone();
                ck_economy::place_hour::prepare_counters(
                    &mut expected.economy,
                    day(12).date().unwrap(),
                );
                assert_ne!(expected, state);
                let result = super::super::run_named_hour(
                    &rules,
                    &mut state,
                    day(12),
                    42,
                    &BTreeMap::from([("zeta".into(), 140)]),
                    &BTreeMap::new(),
                    Some(&handle),
                    &None,
                )
                .unwrap_err();
                assert_eq!(
                    result.downcast_ref::<io::Error>().unwrap().kind(),
                    io::ErrorKind::Other
                );
                assert_eq!(result.to_string(), "temperature is missing");
                assert_eq!(state, expected);
                assert_eq!(state.economy.places[0].counters.last.deaths, 1);
                assert!(!dir.0.join("ARCH").exists());
                assert!(!dir.0.join("LOGS").exists());
            });
    }
}

#[test]
fn named_census_rows_matches_store_and_ignores_unknown_locators() {
    let rules = ck_economy::fixtures::shipped();
    let state = crate::game::GameState {
        economy: ck_economy::EconomyState {
            places: vec![place(&rules, "zeta", &[5, 5]), place(&rules, "alpha", &[5])],
            ..ck_economy::EconomyState::default()
        },
        characters: store_of(vec![
            person(1, "zeta", 0),
            person(2, "zeta", 0),
            person(3, "zeta", 1),
            person(4, "alpha", 0),
            person(5, "ghost", 0),
            person(6, "alpha", 9),
        ]),
        ..crate::game::GameState::default()
    };
    let rows = super::super::named_census_rows(&state, day(12)).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows["zeta"].len(), 2);
    assert_eq!(rows["zeta"][0].men.adults, 2);
    assert_eq!(rows["zeta"][1].men.adults, 1);
    assert_eq!(rows["alpha"].len(), 1);
    assert_eq!(rows["alpha"][0].men.adults, 1);
    assert!(!rows.contains_key("ghost"));
    // Empty store returns zeroed rows per place without failing on population_census.
    let empty_state = crate::game::GameState {
        economy: state.economy,
        characters: CharacterStore::default(),
        ..crate::game::GameState::default()
    };
    let empty_rows = super::super::named_census_rows(&empty_state, day(12)).unwrap();
    assert_eq!(empty_rows["zeta"], vec![Population::default(); 2]);
    assert_eq!(empty_rows["alpha"], vec![Population::default(); 1]);
}
