//! The 768 start (CK-370): a new game of the shipped scenario holds its real figures, their families and the people of its slots; it is
//! deterministic, and its state saves and loads with its archive.

use std::{fs, path::PathBuf};

use ck_characters::{Archive, Character, Departure, Office, PopLocator, Populations};
use ck_economy::EconomyState;
use ck_log::Level;
use ck_sim::{Canonical, Save};

use crate::{
    config::GameConfig,
    game::{
        GameCommand, GameState, apply,
        character_storage::Storage,
        economy::starting_economy,
        setup::{Prepared, Request, prepare},
    },
    testing::Dir,
};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// A new game of the shipped 768 scenario on `seed`: the scratch directory (the game's storage lives in it), the game and the log.
pub(super) fn shipped(seed: u64) -> (Dir, Prepared, Vec<(Level, String)>) {
    let dir = Dir::new();
    let game = GameConfig {
        scenario: assets().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let mut records = Vec::new();
    let prepared = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: None,
            seed: Some(seed),
        },
        || Ok(seed),
        &mut |level, message| records.push((level, message)),
    )
    .expect("a new game of the 768 scenario");
    (dir, prepared, records)
}

#[test]
fn ck462_shipped_first_day_orders_and_prices_match_the_baseline_at_every_place() {
    let (_dir, prepared, _) = shipped(42);
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let day = prepared.simulation.date().unwrap();
    let now = ck_sim::GameTime::from_date(ck_sim::Date { hour: 12, ..day })
        .unwrap()
        .hours();
    ck_economy::fixtures::assert_ck462_shipped_opening_parity(
        &rules,
        &prepared.simulation.state().economy,
        now,
    );
}

#[test]
fn prepared_people_and_opening_preserve_initialized_demography() {
    let dir = Dir::new();
    let config = GameConfig {
        scenario: assets().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let start = || {
        let mut log = Vec::new();
        let game = prepare(
            &Request {
                game: &config,
                vms: &[],
                load: None,
                seed: Some(42),
            },
            || Ok(42),
            &mut |_, text| log.push(text),
        )
        .unwrap();
        (game, log)
    };
    let (built, first) = start();
    let (loaded, second) = start();
    assert!(
        first
            .iter()
            .any(|line| line.starts_with("prepared people: built again"))
    );
    assert!(second.iter().any(|line| line == "prepared people: used"));
    assert!(second.iter().any(|line| line == "prepared opening: used"));
    let pops = built
        .simulation
        .state()
        .economy
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .collect::<Vec<_>>();
    assert!(!pops.is_empty());
    assert!(
        pops.iter()
            .all(|pop| pop.workers == pop.cells.workers()
                && pop.dependents == pop.cells.dependents())
    );
    assert!(
        pops.iter()
            .all(|pop| !pop.disease_state.diseases.is_empty() && pop.condition_states.is_some())
    );
    assert_eq!(built.simulation.state(), loaded.simulation.state());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One private shipped scenario witnesses prepared parts and their invalidation together."
)]
fn shipped_prepared_parts_match_generated_fallback_and_rebuild_changed_inputs() {
    let dir = Dir::new();
    let source = crate::game::prepared::Snapshot::new(&assets(), &dir.0).unwrap();
    let config = GameConfig {
        scenario: source.root().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let start = |config: &GameConfig| {
        let mut lines = Vec::new();
        let game = prepare(
            &Request {
                game: config,
                vms: &[],
                load: None,
                seed: Some(42),
            },
            || Ok(42),
            &mut |level, text| lines.push((level, text)),
        )
        .unwrap();
        (game, lines)
    };
    let (mut built, built_log) = start(&config);
    assert!(
        built_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared people: built again"))
    );
    assert!(
        built_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    let (mut loaded, loaded_log) = start(&config);
    assert!(
        loaded_log
            .iter()
            .any(|(_, line)| line == "prepared people: used")
    );
    assert!(
        loaded_log
            .iter()
            .any(|(_, line)| line == "prepared opening: used")
    );
    let fallback_parent = dir.0.join("fallback");
    fs::create_dir_all(&fallback_parent).unwrap();
    fs::write(fallback_parent.join("prepared"), b"not a directory").unwrap();
    let mut fallback_config = config.clone();
    fallback_config.saves = fallback_parent.join("saves");
    let (mut fallback, fallback_log) = start(&fallback_config);
    assert!(
        fallback_log
            .iter()
            .any(|(level, line)| *level == Level::Warn
                && line.starts_with("prepared people: built and not kept"))
    );
    assert!(
        fallback_log
            .iter()
            .any(|(level, line)| *level == Level::Warn
                && line.starts_with("prepared opening: built and not kept"))
    );
    let pops = built
        .simulation
        .state()
        .economy
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .collect::<Vec<_>>();
    assert!(!pops.is_empty());
    assert!(
        pops.iter()
            .all(|pop| pop.workers == pop.cells.workers()
                && pop.dependents == pop.cells.dependents())
    );
    assert!(
        pops.iter()
            .all(|pop| !pop.disease_state.diseases.is_empty() && pop.condition_states.is_some())
    );
    assert_eq!(built.simulation.state(), loaded.simulation.state());
    assert_eq!(built.simulation.state(), fallback.simulation.state());
    for name in ["ARCH", "LOGS"] {
        let expected = fs::read(built.storage.path.join(name)).unwrap();
        assert_eq!(expected, fs::read(loaded.storage.path.join(name)).unwrap());
        assert_eq!(
            expected,
            fs::read(fallback.storage.path.join(name)).unwrap()
        );
    }
    for _ in 0..24 {
        assert!(built.simulation.step().unwrap().is_empty());
        assert!(loaded.simulation.step().unwrap().is_empty());
        assert!(fallback.simulation.step().unwrap().is_empty());
    }
    assert_eq!(
        built.simulation.digest().unwrap(),
        loaded.simulation.digest().unwrap()
    );
    assert_eq!(
        built.simulation.digest().unwrap(),
        fallback.simulation.digest().unwrap()
    );
    let rules = source.root().join("game/economy.toml");
    let text = fs::read_to_string(&rules).unwrap();
    let changed = text.replacen(
        "limit_hours = { peasant = 48,",
        "limit_hours = { peasant = 49,",
        1,
    );
    assert_ne!(text, changed);
    fs::write(rules, changed).unwrap();
    let (trade_game, log) = start(&config);
    assert!(log.iter().any(|(_, line)| line == "prepared people: used"));
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again (rules changed)"))
    );
    // This changes the generated economy without changing either character registry or the scenario.
    let economy_rules = source.root().join("game/economy.toml");
    let text = fs::read_to_string(&economy_rules).unwrap();
    let changed = text.replacen(
        "herds={ cattle={maximum=25},",
        "herds={ cattle={maximum=50},",
        1,
    );
    assert_ne!(text, changed);
    fs::write(&economy_rules, changed).unwrap();
    let (changed_game, log) = start(&config);
    assert_ne!(
        trade_game.simulation.state().economy,
        changed_game.simulation.state().economy
    );
    assert!(log.iter().any(|(_, line)| {
        line.starts_with("prepared people: built again (starting economy changed)")
    }));
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    let lifecycle = source.root().join("game/lifecycle/life-cycle.toml");
    let text = fs::read_to_string(&lifecycle).unwrap();
    let changed = text.replacen("certain_at = 105", "certain_at = 104", 1);
    assert_ne!(text, changed);
    fs::write(lifecycle, changed).unwrap();
    let (_, log) = start(&config);
    assert!(log.iter().any(|(_, line)| {
        line.starts_with("prepared people: built again (character rules changed)")
    }));
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    let economy_rules = source.root().join("game/economy.toml");
    let text = fs::read_to_string(&economy_rules).unwrap();
    let changed = text.replacen(
        "religions = [\"christianity\", \"irish_paganism\"",
        "religions = [\"irish_paganism\", \"christianity\"",
        1,
    );
    assert_ne!(text, changed);
    fs::write(economy_rules, changed).unwrap();
    let (_, log) = start(&config);
    assert!(log.iter().any(|(_, line)| {
        line.starts_with("prepared people: built again (character rules changed)")
    }));
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    let scenario = config.scenario.join("scenario.toml");
    let text = fs::read_to_string(&scenario).unwrap();
    let seed = format!("start_seed = {}", built.scenario.start_seed);
    let changed = text.replacen(
        &seed,
        &format!("start_seed = {}", built.scenario.start_seed + 1),
        1,
    );
    assert_ne!(text, changed);
    fs::write(scenario, changed).unwrap();
    let (_, log) = start(&config);
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared people: built again"))
    );
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
}

#[test]
fn opening_built_from_snapshot_is_not_reused_after_a_trade_rule_edit() {
    let dir = Dir::new();
    let source = crate::game::prepared::Snapshot::new(&assets(), &dir.0).unwrap();
    let rules = source.root().join("game/economy.toml");
    let text = fs::read_to_string(&rules).unwrap();
    let enabled = text.replacen("looks = false", "looks = true", 1);
    assert_ne!(enabled, text);
    fs::write(&rules, enabled).unwrap();
    let before_edit = crate::game::prepared::Snapshot::new(source.root(), &dir.0).unwrap();
    let text = fs::read_to_string(&rules).unwrap();
    let edited = text.replacen(
        "limit_hours = { peasant = 48,",
        "limit_hours = { peasant = 49,",
        1,
    );
    assert_ne!(edited, text);
    fs::write(rules, edited).unwrap();
    let mut config = GameConfig {
        scenario: before_edit.root().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(true));
    let start = |config: &GameConfig| {
        let mut lines = Vec::new();
        let game = prepare(
            &Request {
                game: config,
                vms: &[],
                load: None,
                seed: Some(42),
            },
            || Ok(42),
            &mut |level, text| lines.push((level, text)),
        )
        .unwrap();
        (game, lines)
    };
    let (_, old_log) = start(&config);
    assert!(
        old_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    config.scenario = source.root().join("scenarios/ireland-768");
    let (new_game, new_log) = start(&config);
    assert!(
        new_log
            .iter()
            .any(|(_, line)| line == "prepared people: used")
    );
    assert!(
        new_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again (rules changed)"))
    );
    let unavailable = dir.0.join("unavailable");
    fs::create_dir_all(&unavailable).unwrap();
    fs::write(unavailable.join("prepared"), b"not a directory").unwrap();
    config.saves = unavailable.join("saves");
    let (clean, _) = start(&config);
    assert_eq!(new_game.simulation.state(), clean.simulation.state());
    for name in ["ARCH", "LOGS"] {
        assert_eq!(
            fs::read(new_game.storage.path.join(name)).unwrap(),
            fs::read(clean.storage.path.join(name)).unwrap()
        );
    }
    crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(false));
}

fn heads(economy: &EconomyState) -> u64 {
    economy
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| pop.workers + pop.dependents)
        .sum()
}

fn clear_opening_death_plans(economy: &mut EconomyState) {
    for place in &mut economy.places {
        for pop in &mut place.pops {
            pop.death_plans = ck_economy::deaths::DeathPlans::default();
        }
    }
}

/// A character of the state or the archive called `name` for whom `keep` holds.
fn find(
    state: &GameState,
    archive: &Archive,
    name: &str,
    keep: impl Fn(&Character) -> bool,
) -> Character {
    state
        .characters
        .iter()
        .cloned()
        .chain(archive.ids().filter_map(|id| archive.get(id).unwrap()))
        .find(|c| c.name == name && keep(c))
        .unwrap_or_else(|| panic!("no character called {name}"))
}

fn locator(place: &str, slot: usize) -> PopLocator {
    PopLocator {
        place: place.to_owned(),
        slot: u32::try_from(slot).unwrap(),
    }
}

/// The pops of a place: slot, type, culture, heads.
fn pops_of(state: &GameState, place: &str) -> Vec<(usize, String, String, u64)> {
    state
        .economy
        .places
        .iter()
        .find(|p| p.id == place)
        .unwrap_or_else(|| panic!("no place {place}"))
        .pops
        .iter()
        .enumerate()
        .map(|(slot, pop)| {
            (
                slot,
                pop.kind.clone(),
                pop.culture.clone(),
                pop.workers + pop.dependents,
            )
        })
        .collect()
}

/// CK-434 review 6: the year witness of `economy-soak --looks` makes the one call the game's daily system makes, with the tables and the
/// climate the game builds. From the same state at the first noon the economy it leaves is the economy the game's noon leaves (what the
/// characters' own passes do to the people is theirs: the stores, prices and orders are compared).
#[test]
fn the_year_witness_day_gives_the_economy_the_games_day_gives() {
    use crate::game::setup::{
        DayInputs, DayTables, WeatherData, degree_hours_for, run_economy_day,
    };
    let (_dir, mut prepared, _) = shipped(42);
    let assets = assets();
    let rules = ck_economy::Rules::load(assets.join("game/economy.toml")).unwrap();
    let scenario = prepared.scenario.clone();
    let tables = DayTables::build(&scenario, Some(&rules)).unwrap();
    let weather = WeatherData::load(&assets, &scenario).unwrap();
    while prepared.simulation.date().unwrap().hour != 12 {
        prepared.simulation.step().unwrap();
    }
    let date = prepared.simulation.date().unwrap();
    let mut witness = prepared.simulation.state().economy.clone();
    assert!(prepared.simulation.step().unwrap().is_empty());
    let games = &prepared.simulation.state().economy;
    let degree_hours = degree_hours_for(Some(&weather), &rules, date).unwrap();
    assert!(degree_hours.values().any(|hours| *hours > 0), "a cold noon");
    run_economy_day(
        &rules,
        &mut witness,
        date,
        &std::collections::BTreeMap::new(),
        &DayInputs {
            quality_by_place: &tables.quality_by_place,
            shelter_by_place: &tables.shelter_by_place,
            nearby_by_place: &tables.nearby_by_place,
            land_by_place: &tables.land_by_place,
            trade_by_place: &tables.trade_by_place,
            degree_hours: &degree_hours,
            latitudes: &std::collections::BTreeMap::new(),
        },
    )
    .unwrap();
    assert_eq!(witness.places.len(), games.places.len());
    for (mine, theirs) in witness.places.iter().zip(&games.places) {
        assert_eq!(mine.prices_milli, theirs.prices_milli, "{} prices", mine.id);
        assert_eq!(
            mine.last_market_orders, theirs.last_market_orders,
            "{} orders",
            mine.id
        );
        for (a, b) in mine.pops.iter().zip(&theirs.pops) {
            assert_eq!(a.stock, b.stock, "{} {} stock", mine.id, a.kind);
        }
        for (a, b) in mine.buildings.iter().zip(&theirs.buildings) {
            assert_eq!(a.stock, b.stock, "{} {} building stock", mine.id, a.kind);
            assert_eq!(
                a.method_levels, b.method_levels,
                "{} {} methods",
                mine.id, a.kind
            );
        }
    }
}

#[test]
fn shipped_herds_follow_seed_and_respect_capacity() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let make = |seed| {
        super::super::economy::starting_economy_seeded(&assets(), &directory, &scenario, seed)
            .unwrap()
            .0
    };
    let state = make(42);
    assert_eq!(state, make(42));
    assert_ne!(state, make(43));
    let horses = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "horses")
        .unwrap();
    for place in &state.places {
        for building in &place.buildings {
            let maxima = ck_economy::herd_rooms(&rules, building).unwrap();
            for ((species, head), maximum) in
                rules.herd_species.iter().zip(&building.herds).zip(maxima)
            {
                assert!(
                    *head <= maximum.unwrap_or(0),
                    "{} {}",
                    place.id,
                    species.animal
                );
            }
        }
    }
    for seat in [
        "ailech",
        "uisneach",
        "cashel",
        "rathcroghan",
        "lyons_hill",
        "downpatrick",
    ] {
        let place = state.places.iter().find(|p| p.id == seat).unwrap();
        assert!(
            place
                .buildings
                .iter()
                .find(|b| b.kind == "demesne")
                .unwrap()
                .herds[horses]
                > 0,
            "{seat}"
        );
    }
    let mut restored = EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    ck_economy::rehydrate_market_prices(&rules, &mut restored).unwrap();
    assert_eq!(state, restored);
    assert!(
        state
            .places
            .iter()
            .flat_map(|p| &p.buildings)
            .any(|b| b.kind == "farm" && (b.herds[1] == 0 || b.herds[2] == 0))
    );
}

/// A running digest of the economy, with every field a building or a place keeps: the stores and the storehouse's per-pop and
/// communal accounts, herds, wages, fees, staffing, the product carries, the production carries, the level records (their
/// methods, grounds, completed paydays, accounts and years of last switch) and every pop whole.
struct EconomyDigest(u64);

impl std::fmt::Write for EconomyDigest {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        for byte in text.bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
        Ok(())
    }
}

fn economy_digest(economy: &EconomyState) -> u64 {
    use std::fmt::Write as _;

    let mut digest = EconomyDigest(0xcbf2_9ce4_8422_2325);
    for place in &economy.places {
        write!(
            digest,
            "{} {:?} {} {} {:?} {:?} {:?}",
            place.id,
            place.prices_milli,
            place.prepared_m2,
            place.development_pm,
            place.price_drift_carries,
            place.counters,
            place.pops
        )
        .unwrap();
        for building in &place.buildings {
            write!(
                digest,
                " {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                building.kind,
                building.levels,
                building.method_levels,
                building.herds,
                building.employment,
                building.stock,
                building.storehouse_accounts,
                building.method_suitability,
                building.herd_birth_carries,
                building.herd_death_carries,
                building.herd_product_carries,
                building.herd_grazing_sums,
                (
                    &building.wage_offers,
                    &building.wage_arrears,
                    &building.wage_current
                ),
                building.fee_pending,
                (
                    &building.fee_carries,
                    &building.wage_history,
                    &building.paid_history,
                    &building.paid_years
                ),
                building.production_carries,
                building.level_records
            )
            .unwrap();
        }
    }
    digest.0
}

#[test]
#[ignore = "year-scale: steps a shipped year; it runs only in the methods.year group, and only when the owner asks for it"]
fn app_long_a_year_of_the_shipped_game_with_seeded_herds_and_levels_that_switch() {
    use std::fmt::Write as _;

    // The prepared game as the game runs it: its own clock from 00:00 on 9 October 768, its scheduler with each place's mean
    // fertility, shelter, nearby places, the character phases and the population floors. The economy after each noon step, from
    // the first noon through the noon of the next anniversary.
    let (_dir, mut prepared, _) = shipped(42);
    assert_eq!(
        prepared.simulation.state().lows,
        crate::game::lows::Lows::default()
    );
    let first = prepared.simulation.date().unwrap();
    assert_eq!(
        (first.year, first.month, first.day, first.hour),
        (768, 10, 9, 0)
    );
    let end = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 769,
        month: 10,
        day: 9,
        hour: 13,
    })
    .unwrap();
    let mut lines = String::new();
    let mut noons = 0_u32;
    while prepared.simulation.time() < end {
        let errors = prepared.simulation.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let now = prepared.simulation.date().unwrap();
        if now.hour == 13 {
            assert_eq!(
                prepared.simulation.state().lows,
                crate::game::lows::Lows::default()
            );
            writeln!(
                lines,
                "{}-{:02}-{:02} {:016x}",
                now.year,
                now.month,
                now.day,
                economy_digest(&prepared.simulation.state().economy)
            )
            .unwrap();
            noons += 1;
        }
    }
    assert_eq!(
        noons, 366,
        "every noon from 9 October 768 through 9 October 769"
    );
    assert_eq!(lines, include_str!("shipped_game_pause_year.txt"));
}

#[test]
fn shipped_sheep_buildings_place_shearers_or_report_the_shortfall() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (economy, report) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let sheep = rules
        .herd_species
        .iter()
        .position(|species| species.animal == "sheep")
        .unwrap();
    let mut placed = 0;
    let mut shortfalls = 0;
    for place in &economy.places {
        for building in &place.buildings {
            let Some(definition) = rules
                .buildings
                .iter()
                .find(|definition| definition.id == building.kind)
            else {
                continue;
            };
            let Some(shearing) = definition
                .methods
                .iter()
                .position(|method| method.id == "shearing")
            else {
                continue;
            };
            let count = building.method_levels[shearing];
            assert!(count <= 1, "{} {}", place.id, building.kind);
            if count > 0 {
                placed += count;
                assert!(building.herds[sheep] > 0, "{} {}", place.id, building.kind);
                let producer = definition.methods[shearing].producer.as_ref().unwrap();
                let staffed = building
                    .employment
                    .iter()
                    .any(|entry| entry.jobs.get(producer).copied().unwrap_or(0) > 0);
                let record = building
                    .level_records
                    .iter()
                    .find(|record| record.method as usize == shearing)
                    .unwrap();
                let message = format!(
                    "{} {} level {}: shearers not staffed",
                    place.id, building.kind, record.number
                );
                assert_eq!(report.contains(&message), !staffed, "{message}");
            } else if building.herds.get(sheep).copied().unwrap_or(0) > 0 {
                shortfalls += 1;
                assert!(
                    building.level_records.iter().all(|record| ![
                        "beekeeping",
                        "river_fishing",
                        "shore_gathering",
                        "seabird_fowling",
                        "monastic_garden"
                    ]
                    .contains(&definition.methods[record.method as usize].id.as_str())),
                    "{} {} has an eligible food level",
                    place.id,
                    building.kind
                );
                let expected = format!(
                    "{} {}: sheep without shearers: no unit left",
                    place.id, building.kind
                );
                assert!(report.contains(&expected), "missing report: {expected}");
            }
        }
    }
    assert!(placed > 0, "the shipped opening places shearing levels");
    eprintln!("shipped sheep buildings: {placed} with shearers, {shortfalls} reported shortfalls");
}

#[test]
fn shipped_opening_places_authored_storage_with_empty_stock_and_keepers() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let starts = ck_economy::ScenarioEconomy::load(directory.join("economy.toml")).unwrap();
    let (economy, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let mut rows = 0;
    let mut staffed = 0;
    for place in &economy.places {
        let authored = starts
            .places
            .get(&place.id)
            .map_or(&[][..], |entry| entry.storage.as_slice());
        let placed = place
            .buildings
            .iter()
            .filter(|building| building.storage.is_some())
            .collect::<Vec<_>>();
        assert_eq!(placed.len(), authored.len(), "{}", place.id);
        for (building, row) in placed.iter().zip(authored) {
            let identity = building.storage.as_ref().unwrap();
            assert_eq!(
                (
                    &building.kind,
                    building.levels,
                    &identity.owner_type,
                    &identity.method
                ),
                (&row.kind, row.levels, &row.owner_type, &row.method),
                "{}",
                place.id
            );
            assert!(
                building.stock.iter().all(|amount| *amount == 0),
                "{}",
                place.id
            );
            staffed += building
                .employment
                .iter()
                .map(|entry| entry.jobs.get("keepers").copied().unwrap_or(0))
                .sum::<u64>();
            rows += 1;
        }
    }
    assert_eq!(rows, 160);
    assert!(staffed > 0);
}

#[test]
fn shipped_start_keeps_a_mature_record_for_every_level_and_they_add_up() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (economy, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut records = 0;
    for building in economy.places.iter().flat_map(|place| &place.buildings) {
        let definition = rules
            .buildings
            .iter()
            .find(|b| b.id == building.kind)
            .unwrap();
        if definition.methods.is_empty() {
            assert!(building.level_records.is_empty(), "{}", building.kind);
            continue;
        }
        // A level cut at the start has no record: the records are the levels that stand.
        assert_eq!(
            building.level_records.len(),
            building.levels as usize,
            "{}",
            building.kind
        );
        let mut counts = vec![0; definition.methods.len()];
        for (number, record) in building.level_records.iter().enumerate() {
            assert_eq!(record.number as usize, number);
            assert_eq!(record.paydays, ck_economy::MATURE_PAYDAYS);
            counts[record.method as usize] += 1;
            records += 1;
        }
        assert_eq!(counts, building.method_levels, "{}", building.kind);
    }
    assert!(records > 0);
    ck_economy::validate_level_records(&rules, &std::collections::BTreeMap::new(), &economy)
        .unwrap();
}

#[test]
fn shipped_start_assigns_fuel_methods_and_all_farm_levels() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (economy, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let mut fuel_levels = 0;
    for place in &economy.places {
        for building in &place.buildings {
            if building.kind == "farm" {
                fuel_levels += building.method_levels[2..].iter().sum::<u32>();
                assert_eq!(building.method_levels.iter().sum::<u32>(), building.levels);
            }
        }
    }
    assert!(fuel_levels > 0);
}

#[test]
fn the_shipped_figures_join_the_scenarios_places_and_pops_before_any_generation() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (economy, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let data = ck_characters::figures::FigureData::parse(
        &fs::read_to_string(directory.join("ireland-768.toml")).unwrap(),
        &fs::read_to_string(directory.join("ireland-768-load.toml")).unwrap(),
    )
    .unwrap();
    // Every figure's place and pop type, every dead parent's, and every slot's place and the pop type of each member exist (no slot member
    // without its pop), on the economy as it starts.
    data.check_pops(&Populations::all_pops(&economy)).unwrap();
    // The two additions of the designer's data: Carraig Aille's noble pop, and Clogher's monks.
    let kinds = |place: &str| -> Vec<String> {
        economy
            .places
            .iter()
            .find(|p| p.id == place)
            .unwrap()
            .pops
            .iter()
            .map(|pop| pop.kind.clone())
            .collect()
    };
    assert!(kinds("carraig_aille").contains(&"noble".to_owned()));
    assert!(kinds("clogher").contains(&"clergy".to_owned()));
    // The scenario hash covers both files (they are found by the scenario directory's name): the same files in a directory of that name give
    // the same hash, and changing a byte of either changes it.
    let hash = crate::game::hashes::scenario_hash(&directory).unwrap();
    let copy = Dir::new();
    let named = copy.0.join("ireland-768");
    fs::create_dir(&named).unwrap();
    for entry in fs::read_dir(&directory).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            fs::copy(entry.path(), named.join(entry.file_name())).unwrap();
        }
    }
    assert_eq!(
        crate::game::hashes::scenario_hash(&named).unwrap(),
        hash,
        "the same files, the same hash"
    );
    for file in ["ireland-768.toml", "ireland-768-load.toml", "houses.toml"] {
        let path = named.join(file);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{text}\n# changed\n")).unwrap();
        assert_ne!(
            crate::game::hashes::scenario_hash(&named).unwrap(),
            hash,
            "{file} joins the scenario hash"
        );
        fs::write(&path, text).unwrap();
    }
    assert_eq!(crate::game::hashes::scenario_hash(&named).unwrap(), hash);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one new game of the shipped scenario, asked every question of the spec's tests in turn: each is a few lines"
)]
fn a_new_game_of_the_768_scenario_starts_with_its_real_figures_and_families() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (before, _) = super::super::economy::starting_economy_seeded(
        &assets(),
        &directory,
        &scenario,
        scenario.start_seed,
    )
    .unwrap();
    let (_dir, prepared, log) = shipped(7);
    let state = prepared.simulation.state();
    let storage = prepared.storage.path.clone();
    let archive = Archive::open(storage.join("ARCH")).unwrap();

    // Every character occupies its sex and age cell, and all cell totals agree with the pop.
    let today = prepared.simulation.time().date().unwrap();
    let mut named =
        std::collections::BTreeMap::<(String, usize), ck_economy::population::Population>::new();
    for character in state.characters.iter() {
        let cells = named
            .entry((character.pop.place.clone(), character.pop.slot as usize))
            .or_default();
        let stages = match character.sex {
            ck_characters::Sex::Female => &mut cells.women,
            ck_characters::Sex::Male => &mut cells.men,
        };
        match ck_characters::events::age_on(character.birth.date().unwrap(), today) {
            0..=5 => stages.infants += 1,
            6..=14 => stages.children += 1,
            15..=59 => stages.adults += 1,
            _ => stages.elders += 1,
        }
    }
    for place in &state.economy.places {
        for (slot, pop) in place.pops.iter().enumerate() {
            assert_eq!(pop.cells.workers(), pop.workers);
            assert_eq!(pop.cells.dependents(), pop.dependents);
            let home = pop.disease_state.home_adults().unwrap().unwrap();
            let rows = place
                .trade
                .jobs
                .iter()
                .filter_map(|job| job.hands.as_ref())
                .filter(|hands| hands.pop as usize == slot)
                .flat_map(|hands| &hands.rows)
                .chain(
                    place
                        .trade
                        .expeditions
                        .iter()
                        .flat_map(|trip| &trip.groups)
                        .filter(|group| group.pop as usize == slot)
                        .flat_map(|group| &group.rows),
                );
            let mut away = ck_economy::SexCounts::default();
            for row in rows {
                match row.sex {
                    ck_economy::population::Sex::Man => away.men += row.count,
                    ck_economy::population::Sex::Woman => away.women += row.count,
                }
            }
            let empty = ck_economy::population::Population::default();
            let known = named.get(&(place.id.clone(), slot)).unwrap_or(&empty);
            assert_eq!(
                home.men + away.men,
                pop.cells.men.adults - known.men.adults,
                "{} pop {slot}: anonymous men",
                place.id
            );
            assert_eq!(
                home.women + away.women,
                pop.cells.women.adults - known.women.adults,
                "{} pop {slot}: anonymous women",
                place.id
            );
            assert_eq!(
                pop.disease_state.diseases.len(),
                7,
                "{} pop {slot}",
                place.id
            );
            for sex in [
                ck_economy::population::Sex::Man,
                ck_economy::population::Sex::Woman,
            ] {
                let child = ck_economy::deaths::DeathPlans::index(
                    sex,
                    ck_economy::population::Stage::Child,
                );
                assert_eq!(
                    pop.disease_state.diseases["tuberculosis"].cells[child].infected,
                    0
                );
            }
            for employment in &pop.employment {
                assert!(
                    employment.sex_totals_valid(),
                    "{} pop {slot}: {employment:?}",
                    place.id
                );
            }
            if let Some(known) = named.get(&(place.id.clone(), slot)) {
                let women_employed: u64 = pop
                    .employment
                    .iter()
                    .flat_map(|e| e.sex_jobs.values())
                    .map(|s| s.women)
                    .sum();
                let men_employed: u64 = pop
                    .employment
                    .iter()
                    .flat_map(|e| e.sex_jobs.values())
                    .map(|s| s.men)
                    .sum();
                assert!(
                    women_employed <= pop.cells.women.adults - known.women.adults,
                    "{} pop {slot}: women overstaffed",
                    place.id
                );
                assert!(
                    men_employed <= pop.cells.men.adults - known.men.adults,
                    "{} pop {slot}: men overstaffed",
                    place.id
                );
                for (all, chars) in [
                    (&pop.cells.women, &known.women),
                    (&pop.cells.men, &known.men),
                ] {
                    assert!(
                        all.infants >= chars.infants
                            && all.children >= chars.children
                            && all.adults >= chars.adults
                            && all.elders >= chars.elders
                    );
                }
            }
        }
    }

    // The start log reports the totals and each pop the safety net raised.
    let lines: Vec<&str> = log.iter().map(|(_, line)| line.as_str()).collect();
    assert!(
        lines.iter().any(|line| line.contains(
            "characters start: 282 real figures (6 dead before the start), 10 dead parents"
        )),
        "{lines:?}"
    );
    assert!(
        (2500..=3500).contains(&state.characters.iter().count()),
        "about 3,000 live characters: {}",
        state.characters.iter().count()
    );

    // Niall Frossach: his pop and house, his office, his byname and his dates.
    let niall = state
        .characters
        .iter()
        .find(|c| c.life.byname == "Frossach")
        .unwrap()
        .clone();
    assert_eq!(niall.name, "Niall");
    assert_eq!(niall.life.house, "cenel_neogain");
    assert_eq!(niall.office, Some(Office::Ruler));
    assert_eq!(niall.birth.date().unwrap().year, 718);
    assert_eq!(
        pops_of(state, &niall.pop.place)[niall.pop.slot as usize].1,
        "noble"
    );
    assert_eq!(niall.pop.place, "ailech");
    // His living spouse is Dúnlaith, and Eithne, his archived wife, stays archived beside her.
    let dunlaith = find(state, &archive, "Dúnlaith", |_| true);
    assert!(
        state.characters.get(dunlaith.id).is_some(),
        "Dúnlaith is live"
    );
    assert!(niall.spouses.contains(&dunlaith.id));
    let eithne = find(state, &archive, "Eithne", |c| {
        c.spouses.contains(&niall.id) && c.death.is_some()
    });
    assert!(
        state.characters.get(eithne.id).is_none(),
        "Eithne is archived, never live"
    );
    assert!(niall.spouses.contains(&eithne.id));
    assert_eq!(eithne.death.unwrap().date().unwrap().year, 768);
    // His son Áed: the named parents, their lineage, and the rivalry with his father at its authored strength.
    let aed = state
        .characters
        .iter()
        .find(|c| c.life.byname == "Oirdnide")
        .unwrap()
        .clone();
    assert_eq!((aed.father, aed.mother), (niall.id, dunlaith.id));
    assert_eq!(aed.genetics.paternal, niall.genetics.paternal);
    assert_eq!(aed.ties.strength(niall.id, "rival"), 3);
    assert_eq!(niall.ties.strength(aed.id, "rival"), 3);

    // A figure who died on 18 May 768 is archived with that date and never live; his rivalry is in his archived record from its append.
    let fer = find(state, &archive, "Fer dá Chrích", |_| true);
    assert_eq!(
        fer.death
            .map(|d| d.date().unwrap())
            .map(|d| (d.year, d.month, d.day)),
        Some((768, 5, 18))
    );
    assert!(state.characters.get(fer.id).is_none());
    let airechtach = find(state, &archive, "Airechtach", |_| true);
    assert!(state.characters.get(airechtach.id).is_some());
    assert_eq!(fer.ties.strength(airechtach.id, "rival"), 2);
    assert_eq!(
        archive.ids().filter(|id| *id == fer.id).count(),
        1,
        "one record"
    );
    // A dead parent with no recorded death is archived as unknown, through a real reopen of the archive.
    let suibne = find(state, &archive, "Suibne", |c| {
        c.life.departure == Departure::DeathUnknown
    });
    assert_eq!(
        Archive::open(storage.join("ARCH"))
            .unwrap()
            .get(suibne.id)
            .unwrap(),
        Some(suibne)
    );

    // The economy additions: Carraig Aille's noble pop and its generated lord; Clogher's monks; Skellig Michael's twelve monks hold its eleven.
    assert!(
        pops_of(state, "carraig_aille")
            .iter()
            .any(|p| p.1 == "noble" && p.2 == "mumu")
    );
    let lord = state
        .characters
        .iter()
        .find(|c| c.life.role == "lord" && c.pop.place == "carraig_aille")
        .unwrap()
        .clone();
    let wife = lord
        .spouses
        .iter()
        .filter_map(|id| state.characters.get(*id))
        .find(|s| s.life.role == "spouse_of_lord")
        .unwrap();
    assert_eq!(wife.life.slot_key, "carraig_aille_household");
    // Carraig Aille has peasants and is not monastic: the generated lord and the wife who fills the spouse slot are both in its noble pop,
    // where the slot puts them (a relative the generator adds is moved only from a monastic place).
    let noble_pop = lord.pop.clone();
    assert_eq!(
        pops_of(state, "carraig_aille")[noble_pop.slot as usize].1,
        "noble"
    );
    assert_eq!(wife.pop, noble_pop, "the wife lives with her husband");
    assert!(
        pops_of(state, "clogher")
            .iter()
            .any(|p| p.1 == "clergy" && p.3 >= 10)
    );
    let skellig = pops_of(state, "skellig_michael");
    let skellig_monks = skellig.iter().find(|p| p.1 == "clergy").unwrap();
    assert_eq!(
        skellig_monks.3, 12,
        "twelve monks: the economy's start, with no addition"
    );
    assert_eq!(
        state
            .characters
            .pop_count(&locator("skellig_michael", skellig_monks.0)),
        11,
        "an abbot and ten monks"
    );

    // The safety net: each pop holds at least its characters, and the report's additions are exactly what the economy gained (head moves
    // conserve heads), pop by pop for the pops it names.
    let (mut raised_total, mut named) = (0, 0);
    for line in &lines {
        if let Some(rest) = line.strip_prefix("characters start: pop ") {
            let by: u64 = rest
                .split("raised by ")
                .nth(1)
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
                .parse()
                .unwrap();
            raised_total += by;
            named += 1;
        }
    }
    assert!(
        named > 0,
        "the safety net raised some pops: its additions are reported"
    );
    let stage_raises: u64 = lines
        .iter()
        .filter_map(|line| {
            line.strip_prefix("characters stages: pop ")?
                .split("raised by ")
                .nth(1)?
                .split(' ')
                .next()?
                .parse::<u64>()
                .ok()
        })
        .sum();
    assert_eq!(
        heads(&state.economy),
        heads(&before) + raised_total + stage_raises,
        "heads conserved but for the reported character floor additions"
    );
    state
        .characters
        .validate_pops(|pop| {
            state
                .economy
                .places
                .iter()
                .find(|p| p.id == pop.place)?
                .pops
                .get(pop.slot as usize)
                .map(|p| p.workers + p.dependents)
        })
        .unwrap();

    // Relatives. Monaincha has no peasant pop: its five monks fill its five heads, its labourer pop holds only the people the research put
    // there, and the monks' surviving generated relatives live at the nearest Mumu peasant pop, Roscrea's.
    let monaincha = pops_of(state, "monaincha");
    let (monk_slot, ..) = monaincha.iter().find(|p| p.1 == "clergy").unwrap();
    assert_eq!(
        state
            .characters
            .pop_count(&locator("monaincha", *monk_slot)),
        5
    );
    let (labourer_slot, ..) = monaincha.iter().find(|p| p.1 == "labourer").unwrap();
    for c in state
        .characters
        .iter()
        .filter(|c| c.pop == locator("monaincha", *labourer_slot))
    {
        assert!(!c.life.slot_key.is_empty(), "{} is no slot member", c.name);
    }
    let peasant_pop_of = |pop: &PopLocator| {
        let (_, kind, culture, _) = &pops_of(state, &pop.place)[pop.slot as usize];
        (kind.clone(), culture.clone())
    };
    let mut living_parents = 0;
    for monk in state
        .characters
        .iter()
        .filter(|c| c.pop == locator("monaincha", *monk_slot))
    {
        for parent in [monk.father, monk.mother]
            .into_iter()
            .filter_map(|id| state.characters.get(id))
        {
            living_parents += 1;
            assert_eq!(parent.pop.place, "roscrea", "the nearest Mumu peasant pop");
            assert_eq!(
                peasant_pop_of(&parent.pop),
                ("peasant".to_owned(), "mumu".to_owned())
            );
        }
    }
    assert!(
        living_parents > 0,
        "the monks have living parents (the seed is fixed), so the rule is exercised"
    );
    // The island places (r15): their labourer pops hold only their slot members, no generated parent lives there and the safety net raises
    // neither; a craftsman's living generated parents live at the nearest Mumu peasant pop.
    let reach = crate::game::setup::marriage_reach(&scenario, u64::MAX);
    for place in ["illaunloughan", "church_island_currane"] {
        assert!(
            !lines
                .iter()
                .any(|line| line.starts_with(&format!("characters start: pop {place}/"))),
            "{place} is raised by the safety net"
        );
        let nearest = reach[place]
            .iter()
            .find(|near| {
                pops_of(state, &near.id)
                    .iter()
                    .any(|p| p.1 == "peasant" && p.2 == "mumu")
            })
            .map(|near| near.id.clone())
            .unwrap();
        let (labourers, ..) = pops_of(state, place)
            .into_iter()
            .find(|p| p.1 == "labourer")
            .unwrap();
        let here = locator(place, labourers);
        let members: Vec<&Character> = state.characters.iter().filter(|c| c.pop == here).collect();
        assert!(!members.is_empty());
        assert!(
            members.iter().all(|c| !c.life.slot_key.is_empty()),
            "{place}: only its slot members"
        );
        let mut parents = 0;
        for member in members {
            for parent in [member.father, member.mother]
                .into_iter()
                .filter_map(|id| state.characters.get(id))
            {
                parents += 1;
                assert_eq!(
                    parent.pop.place, nearest,
                    "{place}: the nearest Mumu peasant pop"
                );
                assert_eq!(peasant_pop_of(&parent.pop).0, "peasant");
            }
        }
        assert!(parents > 0 || place == "church_island_currane", "{place}");
    }
    // Mayo's Northumbrian monks: a surviving generated parent is abroad (archived with that state, no pop or head, never rolled for death).
    let mayo = pops_of(state, "mayo");
    let (mayo_monks, ..) = mayo
        .iter()
        .find(|p| p.1 == "clergy" && p.2 == "northumbrian")
        .unwrap();
    let mut abroad = 0;
    for monk in state
        .characters
        .iter()
        .filter(|c| c.pop == locator("mayo", *mayo_monks))
    {
        for parent in [monk.father, monk.mother] {
            assert!(
                state.characters.get(parent).is_none(),
                "no live relative of a Northumbrian monk"
            );
            let record = archive.get(parent).unwrap().unwrap();
            if record.life.departure == Departure::Abroad {
                abroad += 1;
                assert_eq!(record.death, None);
                assert!(record.archivable());
            } else {
                assert!(record.death.is_some());
            }
        }
    }
    assert!(abroad > 0, "some parents of Mayo's monks are abroad");

    // Dead figures take no head and no live pop: nothing archived is live.
    assert!(archive.ids().all(|id| state.characters.get(id).is_none()));
}

fn assert_opening_conditions(prepared: &Prepared) {
    let pops = prepared
        .simulation
        .state()
        .economy
        .places
        .iter()
        .flat_map(|place| &place.pops);
    assert!(pops.clone().all(|pop| pop.condition_states.is_some()));
    assert!(
        pops.clone()
            .map(|pop| {
                pop.cells.men.marked_infants
                    + pop.cells.men.marked_children
                    + pop.cells.women.marked_infants
                    + pop.cells.women.marked_children
            })
            .sum::<u64>()
            > 0,
        "opening children include disability marks"
    );
    let cancer_cases = pops
        .clone()
        .map(|pop| {
            let conditions = pop.condition_states.as_ref().unwrap();
            let index = conditions
                .ids()
                .iter()
                .position(|id| id == "cancer")
                .unwrap();
            (0..10)
                .map(|cell| conditions.cell(cell).unwrap().states().nth(index).unwrap()[1])
                .sum::<u64>()
        })
        .sum::<u64>();
    assert!(
        cancer_cases > 0,
        "opening adults and elders include cancer cases"
    );
    let two_copies = pops
        .map(|pop| {
            let conditions = pop.condition_states.as_ref().unwrap();
            let index = conditions
                .ids()
                .iter()
                .position(|id| id == "haemochromatosis")
                .unwrap();
            (0..10)
                .map(|cell| {
                    let row = conditions.cell(cell).unwrap().states().nth(index).unwrap();
                    row[1] + row[2]
                })
                .sum::<u64>()
        })
        .sum::<u64>();
    assert!(
        two_copies > 0,
        "opening includes haemochromatosis genotypes"
    );
}

#[test]
fn two_new_games_on_one_seed_are_the_same_and_another_seed_differs_and_the_start_saves_and_loads() {
    let digest = |prepared: &Prepared| {
        let mut bytes = prepared.simulation.state().to_bytes().unwrap();
        bytes.extend(fs::read(prepared.storage.path.join("ARCH")).unwrap());
        bytes.extend(fs::read(prepared.storage.path.join("LOGS")).unwrap());
        ck_sim::fnv1a(&bytes)
    };
    let (_a_dir, a, a_log) = shipped(21);
    let (_b_dir, b, b_log) = shipped(21);
    let (_c_dir, c, _) = shipped(22);
    assert_opening_conditions(&a);
    assert_eq!(
        digest(&a),
        digest(&b),
        "the same seed: the same state, archive and dated logs"
    );
    let mut a_world = a.simulation.state().clone();
    let mut c_world = c.simulation.state().clone();
    let start = a.simulation.time();
    a_world.characters.set_play_seed(768, 21, start);
    c_world.characters.set_play_seed(768, 21, start);
    c_world.economy.waters.seed = a_world.economy.waters.seed;
    assert_eq!(
        a_world, c_world,
        "the starting world is independent of the play seed"
    );
    for name in ["ARCH", "LOGS"] {
        assert_eq!(
            fs::read(a.storage.path.join(name)).unwrap(),
            fs::read(c.storage.path.join(name)).unwrap()
        );
    }
    let report = |log: &[(Level, String)]| -> Vec<String> {
        log.iter()
            .filter(|(_, line)| line.starts_with("characters start"))
            .map(|(_, line)| line.clone())
            .collect()
    };
    assert_eq!(report(&a_log), report(&b_log));

    // Save the start state with its archive and logs, and load it: the state, the archive and the logs come back.
    let seed = 21;
    let save = a.simulation.save(a.identity.meta(seed));
    let mut archive_file = fs::File::open(a.storage.path.join("ARCH")).unwrap();
    let mut log_file = fs::File::open(a.storage.path.join("LOGS")).unwrap();
    let (archive_length, log_length) = (
        archive_file.metadata().unwrap().len(),
        log_file.metadata().unwrap().len(),
    );
    let mut bytes = Vec::new();
    save.write_with_sections(
        &mut bytes,
        &mut [
            (*b"ARCH", archive_length, &mut archive_file),
            (*b"LOGS", log_length, &mut log_file),
        ],
    )
    .unwrap();
    let staging = Storage::fresh_path(&a_dir_parent(&a)).unwrap();
    let (mut loaded, _) = Save::<GameState>::read_with_sections(
        &mut std::io::Cursor::new(&bytes),
        &a.identity.expected(),
        &staging,
        &[*b"ARCH", *b"LOGS"],
    )
    .unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    ck_economy::rehydrate_market_prices(&rules, &mut loaded.state.economy).unwrap();
    let staged = Storage::at(staging, None, None, None);
    Storage::validate(&staged.path, &loaded.state).unwrap();
    assert_eq!(&loaded.state, a.simulation.state());
    let original = Archive::open(a.storage.path.join("ARCH")).unwrap();
    let restored = Archive::open(staged.path.join("ARCH")).unwrap();
    assert_eq!(
        original.ids().collect::<Vec<_>>(),
        restored.ids().collect::<Vec<_>>()
    );
    for id in original.ids() {
        assert_eq!(original.get(id).unwrap(), restored.get(id).unwrap());
    }
    assert_eq!(
        fs::read(a.storage.path.join("LOGS")).unwrap(),
        fs::read(staged.path.join("LOGS")).unwrap()
    );
    // The restored simulation resumes from the loaded state.
    let resumed = ck_sim::Simulation::<GameState, GameCommand>::from_save(
        loaded,
        ck_sim::Scheduler::new(),
        apply,
    )
    .unwrap();
    assert_eq!(resumed.state(), a.simulation.state());
    // CK-390 rule 9: the canonical state and its digest survive a save and a load in this build.
    assert_eq!(
        resumed.digest().unwrap(),
        a.simulation.digest().unwrap(),
        "a load keeps the digest"
    );
}

/// The scratch directory a prepared game's storage is in.
fn a_dir_parent(prepared: &Prepared) -> PathBuf {
    prepared.storage.path.parent().unwrap().to_path_buf()
}

/// A copy of `from` (a directory tree) at `to`.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// An assets root in `dir` holding the shipped rules and map and the 768 scenario as a directory called `name`.
fn assets_with_scenario(dir: &Dir, name: &str) -> PathBuf {
    let root = dir.0.join("assets");
    copy_tree(&assets().join("game"), &root.join("game"));
    copy_tree(&assets().join("map"), &root.join("map"));
    copy_tree(
        &assets().join("scenarios/ireland-768"),
        &root.join("scenarios").join(name),
    );
    root.join("scenarios").join(name)
}

/// The shipped scenario copied under `dir` with its start moved to `day` of October 768, midnight (CK-514: a test that needs a later day of
/// the start steps hours from there, not from the 9th).
fn scenario_starting_on(dir: &Dir, day: u8) -> PathBuf {
    scenario_starting_at(dir, day, 0)
}

/// The same with the start at `hour` of that day.
fn scenario_starting_at(dir: &Dir, day: u8, hour: u8) -> PathBuf {
    let scenario = assets_with_scenario(dir, "ireland-768");
    let file = scenario.join("scenario.toml");
    let text = fs::read_to_string(&file).unwrap();
    let moved = text.replacen(
        "month = 10, day = 9, hour = 0",
        &format!("month = 10, day = {day}, hour = {hour}"),
        1,
    );
    assert_ne!(moved, text, "the shipped start is 9 October, hour 0");
    fs::write(&file, moved).unwrap();
    scenario
}

fn new_game_in(dir: &Dir, scenario: PathBuf, seed: u64) -> Result<Prepared, String> {
    let game = GameConfig {
        scenario,
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    prepare(
        &Request {
            game: &game,
            vms: &[],
            load: None,
            seed: Some(seed),
        },
        || Ok(seed),
        &mut |_, _| {},
    )
}

#[test]
fn half_a_figure_pair_is_refused_and_a_relocated_scenario_still_starts_with_its_characters() {
    // Either file missing is an error, for the hash and for the game: never a start of Ireland without its characters.
    for missing in ["ireland-768-load.toml", "ireland-768.toml"] {
        let dir = Dir::new();
        let scenario = assets_with_scenario(&dir, "ireland-768");
        fs::remove_file(scenario.join(missing)).unwrap();
        let error = crate::game::hashes::scenario_hash(&scenario).unwrap_err();
        assert!(error.contains(&format!("missing {missing}")), "{error}");
        let refused = new_game_in(&dir, scenario, 7)
            .err()
            .expect("a refused start");
        assert!(refused.contains(&format!("missing {missing}")), "{refused}");
    }
    // The same scenario in a directory of another name is found by its own id: the same hash, and the same characters.
    let original =
        crate::game::hashes::scenario_hash(&assets().join("scenarios/ireland-768")).unwrap();
    let dir = Dir::new();
    let moved = assets_with_scenario(&dir, "somewhere-else");
    assert_eq!(
        crate::game::hashes::scenario_hash(&moved).unwrap(),
        original,
        "the hash follows the scenario, not its folder"
    );
    let prepared = new_game_in(&dir, moved, 7).expect("a relocated start");
    let count = prepared.simulation.state().characters.iter().count();
    assert!(
        (2500..=3500).contains(&count),
        "the relocated scenario has its characters: {count}"
    );
    // Both files missing under the Ireland id is an error too: never a start of Ireland without its characters.
    let neither = Dir::new();
    let scenario = assets_with_scenario(&neither, "ireland-768");
    fs::remove_file(scenario.join("ireland-768.toml")).unwrap();
    fs::remove_file(scenario.join("ireland-768-load.toml")).unwrap();
    let refused = new_game_in(&neither, scenario, 7)
        .err()
        .expect("a refused start");
    assert!(
        refused.contains("ireland-768.toml, ireland-768-load.toml"),
        "{refused}"
    );
    // A scenario of another id is outside the start whatever files its folder holds: none, and no error.
    let other = Dir::new();
    let scenario = assets_with_scenario(&other, "ireland-768");
    let toml = fs::read_to_string(scenario.join("scenario.toml")).unwrap();
    fs::write(
        scenario.join("scenario.toml"),
        toml.replace("ireland_768", "some_other_768"),
    )
    .unwrap();
    let with_files = new_game_in(&other, scenario.clone(), 7).expect("another id starts");
    assert_eq!(
        with_files.simulation.state().characters.iter().count(),
        0,
        "the figures of another id are not loaded"
    );
    fs::remove_file(scenario.join("ireland-768.toml")).unwrap();
    fs::remove_file(scenario.join("ireland-768-load.toml")).unwrap();
    let without = new_game_in(&other, scenario, 7).expect("another id without figures starts");
    assert_eq!(without.simulation.state().characters.iter().count(), 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the start run by hand, then every pop reconciled against the log, the ledger's moves and the opening"
)]
fn the_safety_net_report_reconciles_each_pop_with_its_head_moves_and_the_rest_of_the_opening_is_unchanged()
 {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (before, _) = super::super::economy::starting_economy_seeded(
        &assets(),
        &directory,
        &scenario,
        scenario.start_seed,
    )
    .unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let data = ck_characters::figures::FigureData::parse(
        &fs::read_to_string(directory.join("ireland-768.toml")).unwrap(),
        &fs::read_to_string(directory.join("ireland-768-load.toml")).unwrap(),
    )
    .unwrap();
    let start = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    })
    .unwrap();
    // The start run by hand, so that the ledger that makes the head moves can be asked what it did.
    let scratch = Dir::new();
    let (names, reach) = (
        crate::game::setup::place_names(&scenario),
        crate::game::setup::marriage_reach(&scenario, u64::MAX),
    );
    let mut economy = before.clone();
    let mut archive = Archive::open(scratch.0.join("ARCH")).unwrap();
    let mut logs = ck_characters::LifeLog::open(scratch.0.join("LOGS")).unwrap();
    let (report, raised, moved, characters) = {
        let ledger = ck_characters::Ledger::with_nearby(&mut economy, &reach)
            .with_place_names(&names)
            .with_economy_rules(&rules)
            .with_start_safety_net();
        let mut world = ck_characters::World {
            rules: &rules.events,
            personality: &rules.personality,
            genetics: &rules.genetics,
            lifecycle: &rules.lifecycle,
            seed: scenario.start_seed,
            populations: &ledger,
            archive: &mut archive,
            logs: &mut logs,
        };
        let mut characters = ck_characters::CharacterStore::default();
        let report = characters.start_768(&mut world, &data, start).unwrap();
        (report, ledger.raised(), ledger.moved(), characters)
    };
    assert_eq!(
        report.raised, raised,
        "the report is the ledger's own count"
    );
    assert!(!raised.is_empty() && !moved.is_empty());
    // The log of a new game using the scenario start seed names exactly these pops with exactly these increments.
    let (_dir, prepared, log) = shipped(7);
    let mut logged = std::collections::BTreeMap::new();
    for (_, line) in &log {
        if let Some(rest) = line.strip_prefix("characters start: pop ") {
            let (pop, rest) = rest.split_once(" raised by ").unwrap();
            let (place, slot) = pop.split_once('/').unwrap();
            let by: u64 = rest.split(' ').next().unwrap().parse().unwrap();
            logged.insert((place.to_owned(), slot.parse::<u32>().unwrap()), by);
        }
    }
    let ours: std::collections::BTreeMap<(String, u32), u64> = raised
        .iter()
        .map(|(pop, n)| ((pop.place.clone(), pop.slot), *n))
        .collect();
    assert_eq!(
        logged, ours,
        "the start log names the same pops with the same increments"
    );
    let before_stage_reconciliation = economy.clone();
    let mut stage_raises = std::collections::BTreeMap::new();
    crate::game::setup::initialize_character_cells(
        &rules,
        &mut economy,
        &characters,
        start,
        &mut |_, line| {
            if let Some(rest) = line.strip_prefix("characters stages: pop ") {
                let (pop, rest) = rest.split_once(" raised by ").unwrap();
                let (place, slot) = pop.split_once('/').unwrap();
                let by: u64 = rest.split(' ').next().unwrap().parse().unwrap();
                stage_raises.insert((place.to_owned(), slot.parse::<u32>().unwrap()), by);
            }
        },
    )
    .unwrap();
    crate::game::setup::seed_disease_opening(
        &rules,
        &scenario,
        &mut economy,
        &characters,
        scenario.start_seed,
        start,
    )
    .unwrap();
    let weather = crate::game::setup::WeatherData::load(&assets(), &scenario).unwrap();
    let degree_hours =
        crate::game::setup::degree_hours_for(Some(&weather), &rules, start.date().unwrap())
            .unwrap();
    ck_economy::initialize_cold_coverage(&rules, &mut economy, &degree_hours).unwrap();
    ck_economy::place_hour::opening(&rules, &mut economy, start.date().unwrap().hour).unwrap();
    let land = super::super::economy::land_counts(&scenario, &rules.terrain_order).unwrap();
    let land_by_place: std::collections::BTreeMap<_, _> = scenario
        .locations
        .iter()
        .zip(land)
        .map(|(location, land)| (location.id.as_str(), land))
        .collect();
    for place in &mut economy.places {
        ck_economy::seed_opening_pop_fuel(&rules, place, &land_by_place[place.id.as_str()])
            .unwrap();
    }
    economy.waters.seed = 7;
    assert_eq!(
        prepared.simulation.state().economy,
        economy,
        "the game's start is the one run by hand"
    );
    // Reconcile every pop: heads at the end are the heads at the start, plus what the net added, plus the heads that moved in, less those out.
    for (place_after, place_before) in economy.places.iter().zip(&before.places) {
        assert_eq!(place_after.id, place_before.id);
        for (slot, (after, was)) in place_after.pops.iter().zip(&place_before.pops).enumerate() {
            let prior = &before_stage_reconciliation
                .places
                .iter()
                .find(|p| p.id == place_after.id)
                .unwrap()
                .pops[slot];
            let stage_staff_changed = after.employment != prior.employment;
            let pop = PopLocator {
                place: place_after.id.clone(),
                slot: u32::try_from(slot).unwrap(),
            };
            let added = ours
                .get(&(pop.place.clone(), pop.slot))
                .copied()
                .unwrap_or(0);
            let stage_added = stage_raises
                .get(&(pop.place.clone(), pop.slot))
                .copied()
                .unwrap_or(0);
            let moved_in = moved.iter().filter(|(_, to)| *to == pop).count() as u64;
            let moved_out = moved.iter().filter(|(from, _)| *from == pop).count() as u64;
            let (final_heads, initial) = (
                after.workers + after.dependents,
                was.workers + was.dependents,
            );
            assert_eq!(
                final_heads,
                initial + added + stage_added + moved_in - moved_out,
                "{}/{}",
                pop.place,
                pop.slot
            );
            let placed = characters.pop_count(&pop) as u64;
            assert!(
                final_heads >= placed,
                "{}/{}: {final_heads} heads, {placed} characters",
                pop.place,
                pop.slot
            );
            assert_eq!(
                (&after.kind, &after.culture, &after.religion),
                (&was.kind, &was.culture, &was.religion)
            );
            // A pop nothing touched is exactly as it opened.
            if added == 0 && stage_added == 0 && moved_in == 0 && moved_out == 0 {
                let mut expected = was.clone();
                expected.cells = after.cells.clone();
                expected.disease_state = after.disease_state.clone();
                expected.condition_states = after.condition_states.clone();
                expected.cold_state = after.cold_state.clone();
                ck_economy::place_death_plan::opening_pop(
                    &rules,
                    &mut expected,
                    start.date().unwrap().hour,
                )
                .unwrap();
                if stage_staff_changed {
                    expected.employment = after.employment.clone();
                }
                assert_eq!(
                    after, &expected,
                    "{}/{} was not touched apart from its cell split and disease seeding",
                    pop.place, pop.slot
                );
            }
        }
        // Whatever else a place holds is as it opened. A head that moved releases the employed position it held (the cohort rule of a death), so
        // in the places a head moved through only the buildings' employment may differ; everywhere else the whole place but its pops is the same.
        let touched = moved
            .iter()
            .any(|(from, to)| from.place == place_after.id || to.place == place_after.id)
            || place_after
                .buildings
                .iter()
                .zip(
                    &before_stage_reconciliation
                        .places
                        .iter()
                        .find(|p| p.id == place_after.id)
                        .unwrap()
                        .buildings,
                )
                .any(|(after, before)| after.employment != before.employment);
        let (mut after, mut was) = (place_after.clone(), place_before.clone());
        (after.pops, was.pops) = (Vec::new(), Vec::new());
        if touched {
            for building in after.buildings.iter_mut().chain(was.buildings.iter_mut()) {
                building.employment = Vec::new();
            }
        }
        assert!(
            after == was,
            "{} apart from its pops (and employment where a head moved)",
            place_after.id
        );
    }
}

#[test]
fn shipped_network_joins_the_new_paths_to_their_roads() {
    let (_dir, prepared, _) = shipped(7);
    let network = prepared.scenario.network.as_ref().expect("shipped network");
    for (child, place, parent, old) in [
        ("path-taghmon", "taghmon", "chualann-2", "st_mullins"),
        ("path-ardmore", "ardmore", "munster-2", "cloyne"),
    ] {
        let link = network.links.iter().find(|l| l.id == child).unwrap();
        let road = network.links.iter().find(|l| l.id == parent).unwrap();
        let place_node = network
            .nodes
            .iter()
            .find(|n| n.place.as_deref() == Some(place))
            .unwrap();
        let old_node = network
            .nodes
            .iter()
            .find(|n| n.place.as_deref() == Some(old))
            .unwrap();
        let join = network.joins.iter().find(|j| j.link == child).unwrap();
        assert_eq!(link.from_node, place_node.id);
        assert_ne!(link.to_node, old_node.id);
        assert_eq!(join.parent, parent);
        assert_eq!(join.node, link.to_node);
        assert!(!link.stretches.is_empty());
        assert!(road.stretches.iter().any(|(id, _)| {
            let s = network.stretches.iter().find(|s| s.id == *id).unwrap();
            s.from == join.node || s.to == join.node
        }));
    }
}

#[test]
fn weather_is_present_for_every_shipped_place() {
    let (_dir, prepared, _) = shipped(1);
    let view = crate::game::setup::view_builder(prepared.view_wiring())(
        prepared.simulation.state(),
        prepared.simulation.date().unwrap(),
    );
    assert_eq!(view.places.len(), prepared.scenario.locations.len());
    assert!(view.places.iter().all(|place| place.temperature.is_some()));
}

#[test]
fn shipped_population_view_uses_the_same_named_census_as_hiring() {
    let (_dir, prepared, _) = shipped(1);
    let state = prepared.simulation.state();
    let date = prepared.simulation.date().unwrap();
    let when = ck_sim::GameTime::from_date(date).unwrap();
    let census = state.characters.population_census(when).unwrap();
    let view = crate::game::setup::view_builder(prepared.view_wiring())(state, date);
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut named_pops = 0;
    for place in &state.economy.places {
        let shown = view.place(&place.id).unwrap();
        for (index, pop) in place.pops.iter().enumerate() {
            let key = PopLocator {
                place: place.id.clone(),
                slot: u32::try_from(index).unwrap(),
            };
            let named = census.get(&key).cloned().unwrap_or_default();
            named_pops += usize::from(census.contains_key(&key));
            let (working, free) =
                ck_economy::place_ageing::home_workforce(&rules, place, index, &named).unwrap();
            let displayed = &shown.pops[index];
            assert_eq!(displayed.demography.cells, pop.cells);
            assert_eq!(displayed.demography.employed, working);
            assert_eq!(displayed.demography.free, free);
            assert_eq!(displayed.unemployed, free.men + free.women);
        }
    }
    assert!(named_pops > 0);
}

#[test]
fn game_without_backdrop_starts_and_steps_with_an_empty_list() {
    let dir = Dir::new();
    let scenario = assets_with_scenario(&dir, "ireland-768");
    fs::remove_dir_all(dir.0.join("assets/map/backdrop")).unwrap();
    let game = GameConfig {
        scenario,
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let mut prepared = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: None,
            seed: Some(42),
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(
        prepared.simulation.state().lows,
        crate::game::lows::Lows::default()
    );
    for _ in 0..24 {
        assert!(prepared.simulation.step().unwrap().is_empty());
    }
    assert_eq!(
        prepared.simulation.state().lows,
        crate::game::lows::Lows::default()
    );
}

#[test]
fn a_changed_weather_rule_refuses_an_existing_save() {
    let dir = Dir::new();
    let scenario = assets_with_scenario(&dir, "ireland-768");
    let game = GameConfig {
        scenario: scenario.clone(),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let (save, _) = super::setup::write_save(&game, 0, 42);
    let weather = scenario
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("game/weather.toml");
    let source = fs::read_to_string(&weather).unwrap();
    fs::write(
        weather,
        source.replace("wind_sea_factor = 690", "wind_sea_factor = 691"),
    )
    .unwrap();
    let error = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: Some(&save),
            seed: None,
        },
        || Ok(0),
        &mut |_, _| {},
    )
    .err()
    .unwrap();
    assert!(error.contains("rules_hash"), "{error}");
}

#[test]
// Long run: selected by app.long.
fn app_long_backdrop_identity_and_missing_backdrop_are_checked_on_load() {
    for change in ["latitude", "pressure", "remove"] {
        let dir = Dir::new();
        let scenario = assets_with_scenario(&dir, "ireland-768");
        let game = GameConfig {
            scenario: scenario.clone(),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let (save, _) = super::setup::write_save(&game, 0, 42);
        let backdrop = dir.0.join("assets/map/backdrop");
        if change == "latitude" {
            let manifest = backdrop.join("backdrop.toml");
            let text = fs::read_to_string(&manifest).unwrap();
            fs::write(
                manifest,
                text.replacen(
                    "row_latitude_e4 = [749780,",
                    "row_latitude_e4 = [749781,",
                    1,
                ),
            )
            .unwrap();
            ck_map::load_backdrop(&backdrop).unwrap();
        } else if change == "pressure" {
            let path = backdrop.join("pressure.png");
            let file = std::io::BufReader::new(fs::File::open(&path).unwrap());
            let mut reader = png::Decoder::new(file).read_info().unwrap();
            let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
            let info = reader.next_frame(&mut pixels).unwrap();
            pixels.truncate(info.buffer_size());
            let value = u16::from_be_bytes([pixels[0], pixels[1]]) + 1;
            pixels[..2].copy_from_slice(&value.to_be_bytes());
            let file = std::io::BufWriter::new(fs::File::create(&path).unwrap());
            let mut encoder = png::Encoder::new(file, info.width, info.height);
            encoder.set_color(png::ColorType::Grayscale);
            encoder.set_depth(png::BitDepth::Sixteen);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
            ck_map::load_backdrop(&backdrop).unwrap();
        } else {
            fs::remove_dir_all(&backdrop).unwrap();
        }
        let error = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&save),
                seed: None,
            },
            || Ok(0),
            &mut |_, _| {},
        )
        .err()
        .unwrap();
        assert!(error.contains("map hash"), "{change}: {error}");
        if change == "remove" {
            let prepared = new_game_in(&dir, scenario, 42).unwrap();
            let view = crate::game::setup::view_builder(prepared.view_wiring())(
                prepared.simulation.state(),
                prepared.simulation.date().unwrap(),
            );
            assert!(view.places.iter().all(|p| p.wind.is_none()));
        }
    }
}

#[test]
fn invalid_backdrop_format_refuses_start() {
    let dir = Dir::new();
    let scenario = assets_with_scenario(&dir, "ireland-768");
    let manifest = dir.0.join("assets/map/backdrop/backdrop.toml");
    let source = fs::read_to_string(&manifest).unwrap();
    fs::write(manifest, source.replacen("format = 2", "format = 1", 1)).unwrap();
    let error = new_game_in(&dir, scenario, 42).err().unwrap();
    assert!(error.contains("backdrop.toml"), "{error}");
}

#[test]
fn fixture_rows_come_from_the_real_setup_without_affecting_any_hour_of_simulation() {
    // CK-514: the shipped scenario started on 12 October, the day the fixture's last rows begin, so the check steps one day and not four.
    let plain_dir = Dir::new();
    let mut plain = new_game_in(&plain_dir, scenario_starting_on(&plain_dir, 12), 42).unwrap();
    let fixture_dir = Dir::new();
    let config = GameConfig {
        scenario: scenario_starting_on(&fixture_dir, 12),
        saves: fixture_dir.0.join("saves"),
        events_fixture: Some(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/event-log-fixture.toml"),
        ),
    };
    let mut with = prepare(
        &Request {
            game: &config,
            vms: &[],
            load: None,
            seed: Some(42),
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(plain.identity.build, with.identity.build);
    let end = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 10,
        day: 13,
        hour: 0,
    })
    .unwrap();
    while plain.simulation.time() < end {
        assert_eq!(
            plain.simulation.digest().unwrap(),
            with.simulation.digest().unwrap()
        );
        assert!(plain.events.at(plain.simulation.time()).is_empty());
        assert!(plain.simulation.step().unwrap().is_empty());
        assert!(with.simulation.step().unwrap().is_empty());
    }
    assert_eq!(
        plain.simulation.digest().unwrap(),
        with.simulation.digest().unwrap()
    );
    assert_eq!(with.events.at(end).len(), 10);
    drop(plain_dir);
}

#[test]
fn a_save_made_with_a_fixture_loads_without_it_and_restores_log_choices() {
    use crate::game::{
        controls::Control,
        core::{Message, Outputs},
        setup::test_core_running,
    };
    use std::time::Duration;
    let dir = Dir::new();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/event-log-fixture.toml");
    // CK-514: started on 10 October, the day the fixture's first rows begin, so two events show after 12 hours and not 36.
    let mut config = GameConfig {
        scenario: scenario_starting_on(&dir, 10),
        saves: dir.0.join("saves"),
        events_fixture: Some(fixture),
    };
    let started = prepare(
        &Request {
            game: &config,
            vms: &[],
            load: None,
            seed: Some(42),
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    let outputs = Outputs {
        log: Box::new(|_, _| {}),
        publish: Box::new(|_| {}),
        fail: Box::new(|e| panic!("{e}")),
    };
    let mut core = test_core_running(started, config.saves.clone(), outputs);
    let choices = ck_sim::LogChoices {
        storms: false,
        threshold: 40,
        blights: true,
        sort: ck_sim::LogSort::Time,
        descending: true,
    };
    core.dispatch(Message::SetLogChoices(choices), Duration::ZERO);
    core.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
    for second in 1..=12 {
        core.run_wake(Duration::from_secs(second), &mut || None);
    }
    assert_eq!(core.snapshot().events.len(), 2);
    core.dispatch(
        Message::Control(Control::Quicksave),
        Duration::from_secs(12),
    );
    let path = crate::game::saves::quicksave_path(&config.saves);
    assert!(path.exists());
    config.events_fixture = None;
    let loaded = prepare(
        &Request {
            game: &config,
            vms: &[],
            load: Some(&path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(loaded.log_choices, choices);
    assert!(loaded.events.at(loaded.simulation.time()).is_empty());
}
#[test]
fn opening_population_can_advance_anonymous_ageing_without_moving_named_people() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let census = state
        .characters
        .population_census(prepared.simulation.time())
        .unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    for original in &state.economy.places {
        let mut place = original.clone();
        let named = (0..place.pops.len())
            .map(|slot| {
                let key = PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot).unwrap(),
                };
                census.get(&key).cloned().unwrap_or_default()
            })
            .collect::<Vec<_>>();
        ck_economy::place_ageing::advance(&rules, &mut place, &named)
            .unwrap_or_else(|error| panic!("{}: {error}", place.id));
        for (pop, named) in place.pops.iter().zip(named) {
            assert!(pop.cells.without(&named).is_some(), "{}", place.id);
            assert_eq!(pop.workers, pop.cells.workers());
            assert_eq!(pop.dependents, pop.cells.dependents());
        }
    }
}
#[test]
fn opening_population_can_plan_deliveries_from_named_and_anonymous_census() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let census = state
        .characters
        .population_census(prepared.simulation.time())
        .unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    for original in &state.economy.places {
        let mut place = original.clone();
        let named = (0..place.pops.len())
            .map(|slot| {
                let key = PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot).unwrap(),
                };
                census.get(&key).cloned().unwrap_or_default()
            })
            .collect::<Vec<_>>();
        ck_economy::place_births::plan(&rules, &mut place, &named, 0, false)
            .unwrap_or_else(|error| panic!("{}: {error}", place.id));
    }
}
#[test]
fn opening_population_runs_joint_noon_demography() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let when = prepared.simulation.time();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy.clone();
    clear_opening_death_plans(&mut economy);
    let named: std::collections::BTreeMap<_, _> = economy
        .places
        .iter()
        .map(|place| {
            let rows = (0..place.pops.len())
                .map(|slot| {
                    let key = PopLocator {
                        place: place.id.clone(),
                        slot: u32::try_from(slot).unwrap(),
                    };
                    census.get(&key).cloned().unwrap_or_default()
                })
                .collect::<Vec<_>>();
            (place.id.clone(), rows)
        })
        .collect();
    let shelter = economy.places.iter().map(|p| (p.id.clone(), 0)).collect();
    let neighbours = economy
        .places
        .iter()
        .map(|p| (p.id.clone(), Vec::new()))
        .collect();
    let land = economy
        .places
        .iter()
        .map(|p| (p.id.clone(), ck_economy::LandCounts::default()))
        .collect();
    let inputs = ck_economy::place_demography::Inputs {
        named: &named,
        shelter: &shelter,
        neighbours: &neighbours,
        sea_neighbours: &neighbours,
        land: &land,
        seed: 42,
        when,
        month: 1,
        marriage_law: false,
    };
    let before = economy.clone();
    let mut incomplete = named.clone();
    incomplete.remove(&economy.places.last().unwrap().id);
    let bad = ck_economy::place_demography::Inputs {
        named: &incomplete,
        ..inputs
    };
    assert!(ck_economy::place_demography::apply(&rules, &mut economy, &bad).is_err());
    assert_eq!(economy, before);
    let inputs = ck_economy::place_demography::Inputs {
        named: &named,
        ..bad
    };
    ck_economy::place_demography::apply(&rules, &mut economy, &inputs).unwrap();
    for place in &economy.places {
        for (pop, named) in place.pops.iter().zip(&named[&place.id]) {
            assert!(pop.cells.without(named).is_some(), "{}", place.id);
            assert!(pop.death_plans.cells.iter().all(Option::is_some));
        }
    }
}

#[test]
fn opening_population_runs_anonymous_hour_in_work_delivery_cold_order() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let when = ck_sim::GameTime::from_hours(prepared.simulation.time().hours() + 6);
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy.clone();
    let named: std::collections::BTreeMap<_, _> = economy
        .places
        .iter()
        .map(|place| {
            let rows = (0..place.pops.len())
                .map(|slot| {
                    let key = PopLocator {
                        place: place.id.clone(),
                        slot: u32::try_from(slot).unwrap(),
                    };
                    census.get(&key).cloned().unwrap_or_default()
                })
                .collect::<Vec<_>>();
            (place.id.clone(), rows)
        })
        .collect();
    let temperature: std::collections::BTreeMap<_, _> = economy
        .places
        .iter()
        .map(|p| (p.id.clone(), -100))
        .collect();
    clear_opening_death_plans(&mut economy);
    ck_economy::place_hour::opening(&rules, &mut economy, 6).unwrap();
    let before = economy.clone();
    let mut incomplete = temperature.clone();
    incomplete.remove(&economy.places.last().unwrap().id);
    let bad = ck_economy::place_hour::Inputs {
        named: &named,
        temperature: &incomplete,
        seed: 42,
        when,
    };
    assert!(ck_economy::place_hour::apply(&rules, &mut economy, &bad).is_err());
    assert_eq!(economy, before);
    let inputs = ck_economy::place_hour::Inputs {
        temperature: &temperature,
        ..bad
    };
    ck_economy::place_hour::apply(&rules, &mut economy, &inputs).unwrap();
    assert!(
        economy
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .any(|p| p.cold_state.cold_day > num_rational::BigRational::from_integer(0.into()))
    );
    for place in &economy.places {
        for (pop, census) in place.pops.iter().zip(&named[&place.id]) {
            assert!(pop.cells.without(census).is_some(), "{}", place.id);
        }
    }
}

#[test]
fn opening_place_runs_monthly_sex_aware_hiring_without_losing_people() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let when = prepared.simulation.time();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy.clone();
    let index = economy
        .places
        .iter()
        .position(|place| !place.pops.is_empty() && !place.buildings.is_empty())
        .unwrap();
    let place = economy.places.remove(index);
    economy.places = vec![place];
    let place = &economy.places[0];
    let named = std::collections::BTreeMap::from([(
        place.id.clone(),
        (0..place.pops.len())
            .map(|slot| {
                let key = PopLocator {
                    place: place.id.clone(),
                    slot: u32::try_from(slot).unwrap(),
                };
                census.get(&key).cloned().unwrap_or_default()
            })
            .collect::<Vec<_>>(),
    )]);
    let count = |economy: &EconomyState| {
        economy
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .map(|p| p.workers + p.dependents)
            .sum::<u64>()
    };
    let before = count(&economy);
    let nearby = std::collections::BTreeMap::new();
    let degree_hours = std::collections::BTreeMap::new();
    let input = ck_economy::place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    ck_economy::place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(count(&economy), before);
    for building in &economy.places[0].buildings {
        assert!(
            building
                .employment
                .iter()
                .all(ck_economy::Employment::sex_totals_valid)
        );
    }
}

#[test]
fn opening_world_runs_monthly_sex_aware_hiring_without_losing_people() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let census = state
        .characters
        .population_census(prepared.simulation.time())
        .unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy.clone();
    let named = economy
        .places
        .iter()
        .map(|place| {
            let rows = (0..place.pops.len())
                .map(|slot| {
                    let key = PopLocator {
                        place: place.id.clone(),
                        slot: u32::try_from(slot).unwrap(),
                    };
                    census.get(&key).cloned().unwrap_or_default()
                })
                .collect::<Vec<_>>();
            (place.id.clone(), rows)
        })
        .collect();
    let count = |economy: &EconomyState| {
        economy
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .map(|p| p.workers + p.dependents)
            .sum::<u64>()
    };
    let before = count(&economy);
    let nearby = std::collections::BTreeMap::new();
    let degree_hours = std::collections::BTreeMap::new();
    let input = ck_economy::place_hiring::FillInputs {
        named: &named,
        nearby: &nearby,
        degree_hours: &degree_hours,
        placement: None,
    };
    ck_economy::place_hiring::fill_places(&rules, &mut economy, &input).unwrap();
    assert_eq!(count(&economy), before);
    assert!(
        economy
            .places
            .iter()
            .flat_map(|p| &p.buildings)
            .flat_map(|b| &b.employment)
            .all(ck_economy::Employment::sex_totals_valid)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Exercise exact and bounded odds against the same shipped snapshot."
)]
fn named_hourly_odds_use_exact_age_and_the_characters_genetic_condition() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let when = prepared.simulation.time();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let census = state.characters.population_census(when).unwrap();
    let economy = &state.economy;
    let mut person = state.characters.iter().next().unwrap().clone();
    let place = economy
        .places
        .iter()
        .find(|p| p.id == person.pop.place)
        .unwrap();
    let named: Vec<_> = (0..place.pops.len())
        .map(|slot| {
            census
                .get(&locator(&place.id, slot))
                .cloned()
                .unwrap_or_default()
        })
        .collect();
    let date = |year| {
        ck_sim::GameTime::from_date(ck_sim::Date {
            year,
            month: 10,
            day: 9,
            hour: 0,
        })
        .unwrap()
    };
    person.birth = date(708);
    let odds = |person: &Character| {
        ck_characters::mortality::hourly_odds(&rules, place, &named, person, when, 100, None)
            .unwrap()
    };
    let age_index = rules
        .causes
        .cause
        .iter()
        .position(|cause| cause.id == "age")
        .unwrap();
    let genetic_index = rules
        .causes
        .cause
        .iter()
        .position(|cause| cause.id == "cystic_fibrosis")
        .unwrap();
    let mut cache = ck_characters::mortality::PopulationRates::default();
    let cached = |person: &Character, cache: &mut ck_characters::mortality::PopulationRates| {
        ck_characters::mortality::hourly_odds_cached(
            &rules, place, &named, person, when, 100, None, cache,
        )
        .unwrap()
    };
    assert_eq!(cached(&person, &mut cache), odds(&person));
    assert_eq!(cached(&person, &mut cache), odds(&person));
    let sixty = odds(&person);
    // Starvation now follows the person's weight in the hourly cause model,
    // replacing the old aggregate monthly hunger-pressure multiplier.
    let starvation = rules
        .causes
        .cause
        .iter()
        .position(|cause| cause.id == "starvation")
        .unwrap();
    let original_weight = person.life.weight;
    let base_weight = person.base_weight(&rules.genetics);
    person.life.weight = base_weight;
    let fed = odds(&person)[starvation].1.clone();
    person.life.weight = base_weight * 6 / 10;
    let hungry = odds(&person)[starvation].1.clone();
    assert!(hungry > fed);
    person.life.weight = original_weight;
    person.birth = date(700);
    let sixty_eight = odds(&person);
    assert!(sixty_eight[age_index].1 > sixty[age_index].1);
    person.genetics.mendelian.insert(
        "cystic_fibrosis".into(),
        ck_characters::genetics::Mendel {
            copies: 2,
            shows: true,
        },
    );
    let affected = odds(&person);
    assert_eq!(cached(&person, &mut cache), affected);
    // The fast rejection is conservative for every stage, both sexes, severe
    // hunger, and a showing genetic condition, across deterministic streams.
    let mut fast_rejections = 0;
    for year in [768, 762, 753, 709, 708, 664] {
        for sex in [ck_characters::Sex::Male, ck_characters::Sex::Female] {
            let mut sample = person.clone();
            sample.birth = date(year);
            sample.sex = sex;
            sample.life.weight = 0;
            for seed in 0..16 {
                let mut fast_cache = ck_characters::mortality::PopulationRates::default();
                if ck_characters::mortality::provably_misses(
                    &rules,
                    place,
                    &named,
                    &sample,
                    when,
                    100,
                    seed,
                    &mut fast_cache,
                ) {
                    fast_rejections += 1;
                    let total: num_rational::BigRational =
                        odds(&sample).into_iter().map(|(_, chance)| chance).sum();
                    assert!(total < num_rational::BigRational::new(1.into(), 8.into()));
                    let hit =
                        ck_characters::character_stream(seed, sample.id, "hourly.death", when)
                            .draw();
                    assert!(
                        num_bigint::BigInt::from(hit) * total.denom()
                            >= total.numer() * (num_bigint::BigInt::from(1_u8) << 64)
                    );
                }
            }
        }
    }
    assert!(
        fast_rejections > 0,
        "the conservative path must be exercised"
    );
    assert!(affected[genetic_index].1 > sixty_eight[genetic_index].1);
}

#[test]
fn shipped_game_runs_joint_demography_across_two_noons() {
    // CK-514: started at 11:00 on the 9th, so the first noon is an hour away and the second 24 hours after it: 26 hours (two noons cannot
    // be nearer than a day apart), not 37.
    let dir = Dir::new();
    let mut prepared = new_game_in(&dir, scenario_starting_at(&dir, 9, 11), 42).unwrap();
    for hour in 0..26 {
        let errors = prepared.simulation.step().unwrap();
        assert!(errors.is_empty(), "hour {hour}: {errors:?}");
    }
    let state = prepared.simulation.state();
    let named = state
        .characters
        .population_census(prepared.simulation.time())
        .unwrap();
    for place in &state.economy.places {
        for (slot, pop) in place.pops.iter().enumerate() {
            let empty = ck_economy::population::Population::default();
            let census = named.get(&locator(&place.id, slot)).unwrap_or(&empty);
            assert!(pop.cells.without(census).is_some());
            assert!(pop.death_plans.cells.iter().all(Option::is_some));
            assert_eq!(pop.cells.workers(), pop.workers);
            assert_eq!(pop.cells.dependents(), pop.dependents);
        }
    }
    let save_path = dir.0.join("demography-save.ck");
    let save = prepared.simulation.save(prepared.identity.meta(42));
    let mut archive = fs::File::open(prepared.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(prepared.storage.path.join("LOGS")).unwrap();
    let archive_length = archive.metadata().unwrap().len();
    let log_length = logs.metadata().unwrap().len();
    save.write_with_sections(
        &mut fs::File::create(&save_path).unwrap(),
        &mut [
            (*b"ARCH", archive_length, &mut archive),
            (*b"LOGS", log_length, &mut logs),
        ],
    )
    .unwrap();
    let game = GameConfig {
        scenario: dir.0.join("assets/scenarios/ireland-768"),
        saves: dir.0.join("reloaded-saves"),
        events_fixture: None,
    };
    let mut reloaded = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: Some(&save_path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(
        reloaded.simulation.digest().unwrap(),
        prepared.simulation.digest().unwrap()
    );
    assert!(prepared.simulation.step().unwrap().is_empty());
    assert!(reloaded.simulation.step().unwrap().is_empty());
    assert_eq!(
        reloaded.simulation.digest().unwrap(),
        prepared.simulation.digest().unwrap()
    );
}

#[test]
fn shipped_first_of_month_runs_live_hiring_before_noon_plans() {
    let (_dir, prepared, _) = shipped(42);
    let mut state = prepared.simulation.state().clone();
    for day in 10..=31 {
        let when = ck_sim::GameTime::from_date(ck_sim::Date {
            year: 768,
            month: 10,
            day,
            hour: 0,
        })
        .unwrap();
        let populations = ck_characters::Ledger::new(&mut state.economy);
        state
            .characters
            .run_named_age_crossings(&populations, when)
            .unwrap();
    }
    let start = ck_sim::GameTime::from_date(ck_sim::Date {
        year: 768,
        month: 11,
        day: 1,
        hour: 0,
    })
    .unwrap();
    let scheduler = super::super::setup::scheduler_for_demography_test(&prepared);
    let mut game =
        ck_sim::Simulation::<GameState, GameCommand>::new(start, 42, state, scheduler, apply);
    for hour in 0..13 {
        let errors = game.step().unwrap();
        assert!(errors.is_empty(), "hour {hour}: {errors:?}");
    }
    for place in &game.state().economy.places {
        for pop in &place.pops {
            assert_eq!(pop.cells.workers(), pop.workers);
            assert_eq!(pop.cells.dependents(), pop.dependents);
            assert!(pop.death_plans.cells.iter().all(Option::is_some));
        }
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The shipped fixture checks ordinary noon, month start, rollback and hour 12."
)]
fn opening_world_runs_joint_noon_after_consumption() {
    let (_dir, prepared, _) = shipped(42);
    let state = prepared.simulation.state();
    let start = prepared.simulation.time();
    let census = state.characters.population_census(start).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy.clone();
    clear_opening_death_plans(&mut economy);
    let named = economy
        .places
        .iter()
        .map(|place| {
            let rows = (0..place.pops.len())
                .map(|slot| {
                    let key = PopLocator {
                        place: place.id.clone(),
                        slot: u32::try_from(slot).unwrap(),
                    };
                    census.get(&key).cloned().unwrap_or_default()
                })
                .collect::<Vec<_>>();
            (place.id.clone(), rows)
        })
        .collect();
    let shelter = economy
        .places
        .iter()
        .map(|place| (place.id.clone(), 0))
        .collect();
    let neighbours = economy
        .places
        .iter()
        .map(|place| (place.id.clone(), Vec::new()))
        .collect();
    let land = economy
        .places
        .iter()
        .map(|place| (place.id.clone(), ck_economy::LandCounts::default()))
        .collect();
    let quality = std::collections::BTreeMap::new();
    let degree_hours = std::collections::BTreeMap::new();
    let mut date = start.date().unwrap();
    date.hour = 12;
    let input = ck_economy::JointDailyInputs {
        named: &named,
        quality: &quality,
        shelter: &shelter,
        recruitment: &neighbours,
        disease_neighbours: &neighbours,
        disease_sea_neighbours: &neighbours,
        land: &land,
        trade: &neighbours,
        degree_hours: &degree_hours,
        seed: 42,
        latitudes: &std::collections::BTreeMap::new(),
        marriage_law: false,
    };
    let mut incomplete = named.clone();
    incomplete.remove(&economy.places[0].id);
    let invalid = ck_economy::JointDailyInputs {
        named: &incomplete,
        ..input
    };
    let unchanged = economy.clone();
    assert!(ck_economy::run_joint_daily_economy(&rules, &mut economy, date, &invalid).is_err());
    assert_eq!(economy, unchanged);
    ck_economy::run_joint_daily_economy(&rules, &mut economy, date, &input).unwrap();
    for place in &economy.places {
        for pop in &place.pops {
            assert!(
                pop.death_plans.cells.iter().all(Option::is_some),
                "{}",
                place.id
            );
        }
    }
    let mut first_of_month = state.economy.clone();
    clear_opening_death_plans(&mut first_of_month);
    let before = first_of_month
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| pop.workers + pop.dependents)
        .sum::<u64>();
    date.day = 1;
    ck_economy::run_joint_daily_economy(&rules, &mut first_of_month, date, &input).unwrap();
    let after = first_of_month
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| pop.workers + pop.dependents)
        .sum::<u64>();
    assert_eq!(after, before);
    assert!(
        first_of_month
            .places
            .iter()
            .flat_map(|place| &place.pops)
            .all(|pop| pop.death_plans.cells.iter().all(Option::is_some))
    );
    let mut after_named = named.clone();
    for place in &first_of_month.places {
        after_named.get_mut(&place.id).unwrap().resize(
            place.pops.len(),
            ck_economy::population::Population::default(),
        );
    }
    let temperature = first_of_month
        .places
        .iter()
        .map(|place| (place.id.clone(), 100_i64))
        .collect();
    let hour = ck_economy::place_hour::Inputs {
        named: &after_named,
        temperature: &temperature,
        seed: 42,
        when: ck_sim::GameTime::from_date(date).unwrap(),
    };
    ck_economy::place_hour::apply(&rules, &mut first_of_month, &hour).unwrap();
    for place in &first_of_month.places {
        for (pop, named) in place.pops.iter().zip(&after_named[&place.id]) {
            assert!(pop.cells.without(named).is_some(), "{}", place.id);
        }
    }
}

#[test]
fn ck467_accepted_seed_768_reference() {
    // CK-514: the opening's reference (day 0) and the reference one simulated day on (24 steps), the archive and the logs as the game writes
    // them and the economy's digest. CK-486 adds the saved leave carry, so both economy digests include the new field. CK-495 adds three goods, the wright's workshop and its opening owner, so both economy digests move: the archive and the logs do not.
    let (_dir, mut game, _) = shipped(768);
    let mut actuals = Vec::new();
    let mut references = Vec::new();
    for day in [0, 1] {
        if day == 1 {
            for _ in 0..24 {
                assert!(game.simulation.step().unwrap().is_empty());
            }
        }
        let archive = fs::read(game.storage.path.join("ARCH")).unwrap();
        let logs = fs::read(game.storage.path.join("LOGS")).unwrap();
        let expected = if day == 0 {
            (
                3_663_795,
                0x096b_6778_eea1_3be3,
                2_109_934,
                0x0545_8b69_31e6_73b1,
                0xa071_f6fa_baf7_a1f7,
            )
        } else {
            (
                3_663_795,
                0x096b_6778_eea1_3be3,
                2_110_198,
                0xf4e6_df8b_30c0_abfa,
                0x4257_1821_ff6d_acf0,
            )
        };
        actuals.push((
            archive.len(),
            ck_sim::fnv1a(&archive),
            logs.len(),
            ck_sim::fnv1a(&logs),
            economy_digest(&game.simulation.state().economy),
        ));
        references.push(expected);
    }
    assert_eq!(actuals, references);
}

/// CK-495 section 5: the 768 start places a wright's workshop where the rule says and nowhere else. A place whose radius holds at least
/// four forest cells (one woodcutting level's claim) has one, of two levels at the largest places (a settlement of size 3 or more, or a
/// monastery of size 4) and of one level elsewhere; a place with fewer has none. The placement is ordinary scenario data, so a scenario
/// with a workshop added or taken away loads without complaint.
#[test]
fn the_768_start_places_a_wrights_workshop_exactly_where_the_rule_says() {
    use crate::game::economy::land_counts;
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let (economy, _) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let land = land_counts(&scenario, &rules.terrain_order).unwrap();
    let (mut with, mut two) = (0, 0);
    for (location, land) in scenario
        .locations
        .iter()
        .zip(land)
        .filter(|(location, _)| !location.abandoned)
    {
        let kind = &scenario.location_kinds.kinds[location.kind_index].id;
        let forest = land.land_cells.get("forest").copied().unwrap_or(0);
        let expected = if forest < 4 {
            0
        } else if (kind == "monastery" && location.size == 4)
            || (kind != "monastery" && location.size >= 3)
        {
            2
        } else {
            1
        };
        let place = economy
            .places
            .iter()
            .find(|place| place.id == location.id)
            .unwrap();
        let levels: u32 = place
            .buildings
            .iter()
            .filter(|building| building.kind == "wright")
            .map(|building| building.levels)
            .sum();
        assert_eq!(
            levels, expected,
            "{} ({kind}, size {}, {forest} forest cells)",
            location.id, location.size
        );
        with += u32::from(expected > 0);
        two += u32::from(expected == 2);
    }
    assert!(
        with > 0 && two > 0,
        "{with} places have a workshop, {two} of two levels"
    );
    // The same scenario, edited by hand: one workshop taken from the first place that has one and one added to a place that has none.
    let has = economy
        .places
        .iter()
        .find(|place| place.buildings.iter().any(|b| b.kind == "wright"))
        .unwrap()
        .id
        .clone();
    let has_not = economy
        .places
        .iter()
        .find(|place| place.buildings.iter().all(|b| b.kind != "wright"))
        .unwrap()
        .id
        .clone();
    let text = fs::read_to_string(directory.join("economy.toml")).unwrap();
    let mut edited_text = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with("[places.") {
            inside = line == format!("[places.{has}]");
            if line == format!("[places.{has_not}]") {
                edited_text.push(line.to_owned());
                edited_text.push("wright_levels=1".to_owned());
                continue;
            }
        }
        if inside && line.starts_with("wright_levels=") {
            continue;
        }
        edited_text.push(line.to_owned());
    }
    let edited_directory = Dir::new();
    fs::write(
        edited_directory.0.join("economy.toml"),
        edited_text.join("\n"),
    )
    .unwrap();
    let (edited, _) = starting_economy(&assets(), &edited_directory.0, &scenario)
        .unwrap_or_else(|error| panic!("the edited scenario loads: {error}"));
    let wrights = |state: &EconomyState, id: &str| -> u32 {
        state
            .places
            .iter()
            .find(|place| place.id == id)
            .unwrap()
            .buildings
            .iter()
            .filter(|building| building.kind == "wright")
            .map(|building| building.levels)
            .sum()
    };
    assert_eq!(wrights(&edited, &has), 0);
    assert_eq!(wrights(&edited, &has_not), 1);
}
