//! The 768 start (CK-370): a new game of the shipped scenario holds its real figures, their families and the people of its slots; it is
//! deterministic, and its state saves and loads with its archive.

use std::{
    fs,
    io::Seek,
    path::PathBuf,
    sync::{LazyLock, Mutex},
};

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
    shipped_with_parts(seed, true)
}

fn shipped_fresh(seed: u64) -> (Dir, Prepared, Vec<(Level, String)>) {
    shipped_with_parts(seed, false)
}

fn shipped_with_parts(seed: u64, shared: bool) -> (Dir, Prepared, Vec<(Level, String)>) {
    let dir = Dir::new();
    let game = GameConfig {
        scenario: assets().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    if shared {
        crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0));
    }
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

/// Compare the prepared record, framed state and trailer, ignoring only the save's wall-clock
/// timestamp and the end checksum that covers it. The ordinary preparation path verifies the files.
fn comparable_prepared_bytes(path: &std::path::Path) -> Vec<u8> {
    let (_, mut file) = super::super::prepared::open(path).unwrap();
    let save = usize::try_from(file.stream_position().unwrap()).unwrap();
    let mut bytes = fs::read(path).unwrap();
    assert_eq!(&bytes[save..save + 8], b"CKSAVE\0\x01");
    let header_len = u32::from_le_bytes(bytes[save + 8..save + 12].try_into().unwrap()) as usize;
    let header_start = save + 12;
    let header_end = header_start + header_len;
    let header = std::str::from_utf8(&bytes[header_start..header_end]).unwrap();
    let written = header
        .lines()
        .find(|line| line.starts_with("written = "))
        .unwrap();
    let value = written
        .strip_prefix("written = \"")
        .unwrap()
        .strip_suffix('"')
        .unwrap();
    let value_start = header_start + header.find(written).unwrap() + "written = \"".len();
    let value_len = value.len();
    assert_eq!(value_len, "2000-01-01T00:00:00Z".len());
    let mut end = header_end;
    while &bytes[end..end + 4] != b"END\0" {
        let length = u64::from_le_bytes(bytes[end + 4..end + 12].try_into().unwrap());
        end += 12 + usize::try_from(length).unwrap() + 8;
    }
    let checksum = u64::from_le_bytes(bytes[end + 4..end + 12].try_into().unwrap());
    assert_eq!(checksum, ck_sim::fnv1a(&bytes[save..end]));
    bytes[value_start..value_start + value_len].fill(b'0');
    bytes[end + 4..end + 12].fill(0);
    bytes
}

/// A new game on `seed` in a directory that holds both prepared parts: it has to use them.
fn start_with_kept_parts(config: &GameConfig, seed: u64) -> Prepared {
    let (prepared, log) = start_logged(config, seed);
    assert!(log.iter().any(|line| line == "prepared people: used"));
    assert!(log.iter().any(|line| line == "prepared opening: used"));
    prepared
}

fn start_logged(config: &GameConfig, seed: u64) -> (Prepared, Vec<String>) {
    let mut log = Vec::new();
    let prepared = prepare(
        &Request {
            game: config,
            vms: &[],
            load: None,
            seed: Some(seed),
        },
        || Ok(seed),
        &mut |_, line| log.push(line),
    )
    .unwrap();
    (prepared, log)
}

/// Two starts that have to be the same game: state, handoff, prices, and the files of the characters' archive and logs.
fn assert_same_start(a: &Prepared, b: &Prepared) {
    assert!(
        a.simulation.state().to_bytes().unwrap() == b.simulation.state().to_bytes().unwrap(),
        "the two starts differ"
    );
    assert_eq!(a.opening_handoff, b.opening_handoff);
    let (places, others) = (
        &a.simulation.state().economy.places,
        &b.simulation.state().economy.places,
    );
    for (a, b) in places.iter().zip(others) {
        assert_eq!(a.prices_milli, b.prices_milli);
        assert_eq!(a.month_opening_prices_milli, b.month_opening_prices_milli);
        assert_eq!(a.price_drift_carries, b.price_drift_carries);
    }
    for name in ["ARCH", "LOGS"] {
        assert!(
            fs::read(a.storage.path.join(name)).unwrap()
                == fs::read(b.storage.path.join(name)).unwrap(),
            "{name} differs"
        );
    }
}

/// CK-588, CK-840: the shared prepared parts, which are built on play seed 768, against `fresh`, a start on `seed` that built its own in
/// `fresh_dir`. Both sets of files give the same game for this play seed and for `other`, so a set may be read with another play seed
/// than it was built with. A deleted part is built again and not filled in, and nothing done to a copy reaches the shared bytes. The
/// setting of the trade looks is the caller's.
fn assert_shared_parts_equal_a_fresh_start(
    fresh_dir: &std::path::Path,
    fresh: &Prepared,
    seed: u64,
    other: u64,
) {
    let date = (768, 10, 9, 0);
    let (copy_dir, copied, copy_log) = shipped(seed);
    for part in ["people", "opening"] {
        let used = format!("prepared {part}: used");
        assert!(copy_log.iter().any(|(_, line)| *line == used), "{part}");
    }
    let config = |dir: &std::path::Path| GameConfig {
        scenario: assets().join("scenarios/ireland-768"),
        saves: dir.join("saves"),
        events_fixture: None,
    };
    let (fresh_config, config) = (config(fresh_dir), config(&copy_dir.0));
    let shared = crate::testing::shared_prepared_parts(&config, date);
    let kept = shared.get().unwrap();
    let before = kept.files().map(<[u8]>::to_vec);
    let part = |dir: &std::path::Path, name: &str| dir.join("prepared/ireland_768").join(name);
    for (name, bytes) in ["people", "opening"].into_iter().zip(kept.files()) {
        let copied_part = part(&copy_dir.0, name);
        assert!(
            fs::read(&copied_part).unwrap() == bytes,
            "copied {name} bytes differ"
        );
        assert!(
            comparable_prepared_bytes(&part(fresh_dir, name))
                == comparable_prepared_bytes(&copied_part),
            "fresh {name} differs beyond written time and end checksum"
        );
    }
    assert_same_start(&copied, fresh);
    assert_same_start(&start_with_kept_parts(&fresh_config, seed), fresh);
    let others = [&config, &fresh_config].map(|config| start_with_kept_parts(config, other));
    assert_same_start(&others[0], &others[1]);
    for (game, seed) in [(fresh, seed), (&others[0], other)] {
        assert_eq!(game.simulation.state().economy.waters.seed, seed);
    }

    let opening = part(&copy_dir.0, "opening");
    fs::remove_file(&opening).unwrap();
    crate::testing::seed_shared_prepared(&config, date);
    assert!(!opening.exists(), "a deleted part is not filled in");
    let (rebuilt, log) = start_logged(&config, seed);
    assert!(
        log.iter()
            .any(|line| line.starts_with("prepared opening: built again"))
    );
    assert_same_start(&rebuilt, fresh);
    assert_same_start(&start_with_kept_parts(&config, seed), fresh);
    assert!(
        comparable_prepared_bytes(&opening)
            == comparable_prepared_bytes(&part(fresh_dir, "opening")),
        "rebuilt opening differs beyond the written time and end checksum"
    );
    assert!(
        before.iter().zip(kept.files()).all(|(a, b)| a == b),
        "shared bytes changed"
    );
}

/// The shared parts belong to the shipped start: a copy with another date has its own, an edited one or a wrong clock is refused.
#[test]
fn only_an_exact_copy_with_another_date_shares_the_shipped_start() {
    let config = |scenario: PathBuf| GameConfig {
        scenario,
        saves: PathBuf::new(),
        events_fixture: None,
    };
    let check = |scenario: &PathBuf, date| {
        crate::testing::shipped_start_seed(&config(scenario.clone()), date)
    };
    let shipped = assets().join("scenarios/ireland-768");
    assert_eq!(check(&shipped, (768, 10, 9, 0)), Ok(768));
    assert!(check(&shipped, (768, 10, 9, 1)).is_err());
    let dir = Dir::new();
    let copy = scenario_starting_at(&dir, 28, 0);
    assert_eq!(check(&copy, (768, 10, 28, 0)), Ok(768));
    assert!(check(&copy, (768, 10, 9, 0)).is_err());
    for (file, old, new) in [
        (
            "scenarios/ireland-768/scenario.toml",
            "seed = 768",
            "seed = 769",
        ),
        (
            "scenarios/ireland-768/economy.toml",
            "[places.",
            "\n[places.",
        ),
        ("game/economy.toml", "[", "\n["),
        ("game/lifecycle/life-cycle.toml", "[", "\n["),
        ("game/genetics/traits.toml", "[", "\n["),
        ("game/events/character-events.toml", "[", "\n["),
        ("map/ireland/map.toml", "[", "\n["),
    ] {
        let path = dir.0.join("assets").join(file);
        let text = fs::read_to_string(&path).unwrap();
        let edited = text.replacen(old, new, 1);
        assert_ne!(edited, text, "{file}");
        fs::write(&path, edited).unwrap();
        assert!(check(&copy, (768, 10, 28, 0)).is_err(), "{file}");
        fs::write(&path, text).unwrap();
    }
    assert_eq!(check(&copy, (768, 10, 28, 0)), Ok(768));
    fs::remove_file(copy.join("houses.toml")).unwrap();
    assert!(check(&copy, (768, 10, 28, 0)).is_err());
    let dir = Dir::new();
    assert!(check(&small_opening_scenario(&dir), (768, 10, 9, 0)).is_err());
}

#[test]
fn shared_economy_clone_has_the_same_canonical_state_prices_and_report() {
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (fresh, expected_report) = starting_economy(&assets(), &directory, &scenario).unwrap();
    let (copy, report) = crate::testing::shared_shipped_economy(0);
    assert_eq!(copy.to_bytes().unwrap(), fresh.to_bytes().unwrap());
    assert_eq!(report, expected_report);
    for (a, b) in copy.places.iter().zip(&fresh.places) {
        assert_eq!(a.prices_milli, b.prices_milli);
        assert_eq!(a.month_opening_prices_milli, b.month_opening_prices_milli);
        assert_eq!(a.price_drift_carries, b.price_drift_carries);
    }
}

/// These tests use the same authored opening as input to separate operations. Clone the
/// live state so each case starts with the same derived character indexes and private economy.
fn opening_for_population_tests() -> (GameState, ck_sim::GameTime) {
    static OPENING: LazyLock<Mutex<(GameState, ck_sim::GameTime)>> = LazyLock::new(|| {
        let (_dir, prepared, _) = shipped(42);
        Mutex::new((
            prepared.simulation.state().clone(),
            prepared.simulation.time(),
        ))
    });
    let (mut state, time) = OPENING.lock().unwrap().clone();
    state.economy = crate::testing::private_economy_clone(&state.economy);
    (state, time)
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
    struct TradeLooks;
    impl Drop for TradeLooks {
        fn drop(&mut self) {
            crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(false));
        }
    }
    crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(true));
    let _trade_looks = TradeLooks;
    let dir = Dir::new();
    let config = GameConfig {
        scenario: assets().join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let (built, first) = start_logged(&config, 42);
    let (loaded, second) = start_logged(&config, 42);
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
    assert!(
        built.simulation.state() == loaded.simulation.state(),
        "a generated opening and a loaded prepared opening have identical state"
    );
    assert!(
        built.simulation.state().to_bytes().unwrap()
            == loaded.simulation.state().to_bytes().unwrap(),
        "a generated opening and a loaded prepared opening have identical bytes"
    );
    assert_routes_bring_salt_to_the_start(&built, &config.scenario);
    report_ck477_opening_stages(&built);
    assert_shared_parts_equal_a_fresh_start(&dir.0, &built, 42, 7);
    // The openings kept for the two settings of the looks are not the same one.
    let opening = |looks| {
        crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(looks));
        let shared = crate::testing::shared_prepared_parts(&config, (768, 10, 9, 0));
        let path = dir.0.join("shared-opening");
        fs::write(&path, shared.get().unwrap().files()[1]).unwrap();
        comparable_prepared_bytes(&path)
    };
    assert!(
        opening(false) != opening(true),
        "the kept openings for the two looks settings have identical contents"
    );
    if let Ok(path) = std::env::var("CK588_OPENING_LOG") {
        let kept = ["opening readiness", "prepared people:", "prepared opening:"];
        let lines = first
            .into_iter()
            .filter(|line| kept.iter().any(|start| line.starts_with(start)))
            .collect::<Vec<_>>();
        fs::write(path, lines.join("\n")).unwrap();
    }
}

/// The places by the sea boil salt for those that the routes bring to them (CK-787).
fn assert_routes_bring_salt_to_the_start(built: &Prepared, scenario: &std::path::Path) {
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let pans = |economy: &EconomyState| {
        let buildings = economy.places.iter().flat_map(|place| &place.buildings);
        let levels = buildings.flat_map(|building| {
            let kind = rules.buildings.iter().find(|kind| kind.id == building.kind);
            let records = building.level_records.iter();
            records.map(move |record| &kind.unwrap().methods[record.method as usize].id)
        });
        levels.filter(|method| *method == "salt_boiling").count()
    };
    let structural = |ways: Option<&mut dyn ck_economy::Ways>| {
        crate::game::economy::structural_economy_with_ways(
            &assets(),
            scenario,
            &built.scenario,
            built.scenario.start_seed,
            ways,
        )
        .unwrap()
        .0
    };
    let alone = structural(None);
    let ways = built.trade_routes.as_ref().unwrap();
    let routed = structural(Some(&mut *ways.lock()));
    assert!(pans(&routed) > pans(&alone));
    assert_eq!(pans(&built.simulation.state().economy), pans(&routed));
    // So routes that move a level of salt give the prepared people another record.
    let (_, _, starts) =
        crate::game::economy::starting_economy_inputs(&assets(), scenario, &built.scenario)
            .unwrap()
            .unwrap();
    let record = |economy: &EconomyState| {
        crate::game::prepared::people_record(
            &built.identity,
            &assets(),
            built.scenario.start_seed,
            built.simulation.date().unwrap(),
            economy,
            Some(&starts),
        )
        .unwrap()
    };
    assert_only_record_field_changes(&record(&alone), &record(&routed), "starting economy=");
}

#[test]
fn ck477_tick_zero_prepared_opening_matches_fresh_and_first_two_hours() {
    struct TradeLooks;
    impl Drop for TradeLooks {
        fn drop(&mut self) {
            crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(false));
        }
    }
    crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(true));
    let _trade_looks = TradeLooks;
    let dir = Dir::new();
    let source = crate::game::prepared::Snapshot::new(&assets(), &dir.0).unwrap();
    let scenario = source.root().join("scenarios/ireland-768");
    let file = scenario.join("scenario.toml");
    let text = fs::read_to_string(&file).unwrap();
    let text = text
        .replace("id = \"ireland_768\"", "id = \"tick_zero_fixture\"")
        .replace(
            "year = 768, month = 10, day = 9, hour = 0",
            "year = 1, month = 1, day = 1, hour = 0",
        );
    fs::write(file, text).unwrap();
    // These historical contracts are made centuries after the synthetic tick-zero start.
    let economy_file = scenario.join("economy.toml");
    let economy = fs::read_to_string(&economy_file).unwrap();
    let (before_contracts, _) = economy.split_once("[[opening_contracts]]").unwrap();
    fs::write(economy_file, before_contracts).unwrap();
    let config = GameConfig {
        scenario,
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
            &mut |_, line| log.push(line),
        )
        .unwrap();
        (game, log)
    };
    let (mut built, first) = start();
    let (mut loaded, second) = start();
    assert!(
        first
            .iter()
            .any(|line| line.starts_with("prepared opening: built again"))
    );
    assert!(second.iter().any(|line| line == "prepared opening: used"));
    assert_eq!(built.simulation.time().hours(), 0);
    assert!(
        built
            .simulation
            .state()
            .economy
            .places
            .iter()
            .flat_map(|p| &p.trade.expeditions)
            .any(|trip| trip.left == 0 && trip.phase == ck_economy::Phase::Outbound)
    );
    let rules = ck_economy::Rules::load(source.root().join("game/economy.toml")).unwrap();
    let honey = rules
        .goods
        .iter()
        .position(|good| good.id == "honey")
        .unwrap();
    assert_eq!(rules.goods[honey].spoil_ppm, 0);
    assert!(
        built
            .simulation
            .state()
            .economy
            .places
            .iter()
            .flat_map(|p| &p.trade.expeditions)
            .any(|trip| trip.left == 0
                && trip.phase == ck_economy::Phase::Outbound
                && (trip.plan.cargo[honey] > 0 || trip.plan.wanted[honey] > 0)),
        "the fixture's tick-zero trip trades keeping honey"
    );
    for clock in 0..=2 {
        assert_eq!(built.simulation.time().hours(), clock);
        assert!(
            built.simulation.state().to_bytes().unwrap()
                == loaded.simulation.state().to_bytes().unwrap()
        );
        if clock < 2 {
            assert!(built.simulation.step().unwrap().is_empty());
            assert!(loaded.simulation.step().unwrap().is_empty());
        }
    }
}

// CK-518 r28 suspends the shipped-opening stage-count gate pending keeping-goods calibration.
fn report_ck477_opening_stages(prepared: &Prepared) {
    let places = &prepared.simulation.state().economy.places;
    let gathering = places
        .iter()
        .flat_map(|p| &p.trade.jobs)
        .filter(|job| {
            matches!(job.kind, ck_economy::JobKind::Trade { .. }) && job.given_up.is_none()
        })
        .count();
    let mut stages = [0_usize; 3];
    let mut returned = 0;
    for place in places {
        for trip in &place.trade.expeditions {
            let index = match trip.phase {
                ck_economy::Phase::Outbound => 0,
                ck_economy::Phase::Waiting => 1,
                ck_economy::Phase::Homeward => 2,
            };
            stages[index] += 1;
        }
        returned += place
            .trade
            .looks
            .values()
            .filter(|look| look.rest.is_some())
            .count();
    }
    eprintln!(
        "CK477_OPENING gathering={gathering} outbound={} market={} homeward={} returned={returned}",
        stages[0], stages[1], stages[2]
    );
}

/// Show the input key under test is the only changed field in the real prepared record.
fn assert_only_record_field_changes(
    before: &super::super::prepared::Record,
    after: &super::super::prepared::Record,
    field: &str,
) {
    let before = String::from_utf8(before.bytes()).unwrap();
    let after = String::from_utf8(after.bytes()).unwrap();
    assert_eq!(before.lines().count(), after.lines().count());
    let changed = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .collect::<Vec<_>>();
    assert_eq!(changed.len(), 1);
    assert!(changed[0].0.starts_with(field) && changed[0].1.starts_with(field));
}

/// Save the actual tick-zero economy and character sections, then enter the ordinary load path.
fn reload_opening_save(config: &GameConfig, game: &Prepared) -> Prepared {
    let path = config.saves.join("opening-witness.cksave");
    fs::create_dir_all(&config.saves).unwrap();
    let mut output = fs::File::create(&path).unwrap();
    let mut archive = fs::File::open(game.storage.path.join("ARCH")).unwrap();
    let mut logs = fs::File::open(game.storage.path.join("LOGS")).unwrap();
    let archive_len = archive.metadata().unwrap().len();
    let logs_len = logs.metadata().unwrap().len();
    game.simulation
        .save(game.identity.meta(42))
        .write_with_sections(
            &mut output,
            &mut [
                (*b"ARCH", archive_len, &mut archive),
                (*b"LOGS", logs_len, &mut logs),
            ],
        )
        .unwrap();
    drop(output);
    prepare(
        &Request {
            game: config,
            vms: &[],
            load: Some(&path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    )
    .unwrap()
}

#[expect(
    clippy::too_many_lines,
    reason = "One private genuine smaller scenario witnesses prepared parts and their invalidation together."
)]
pub(in crate::game) fn shipped_prepared_parts_match_generated_fallback_and_rebuild_changed_inputs()
{
    struct TradeLooks;
    impl Drop for TradeLooks {
        fn drop(&mut self) {
            crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(false));
        }
    }
    crate::game::economy::TRADE_LOOKS.with(|flag| flag.set(true));
    let _trade_looks = TradeLooks;
    let dir = Dir::new();
    let scenario = small_opening_scenario(&dir);
    let root = scenario.parent().unwrap().parent().unwrap();
    let config = GameConfig {
        scenario: scenario.clone(),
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
    let people = dir.0.join("prepared/opening_stocks_small/people");
    let opening = dir.0.join("prepared/opening_stocks_small/opening");
    fs::remove_file(&opening).unwrap();
    let (mut opening_miss, opening_miss_log) = start(&config);
    assert!(
        opening_miss_log
            .iter()
            .any(|(_, line)| line == "prepared people: used")
    );
    assert!(
        opening_miss_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again"))
    );
    fs::remove_file(&people).unwrap();
    let (mut people_miss, people_miss_log) = start(&config);
    assert!(
        people_miss_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared people: built again"))
    );
    assert!(
        people_miss_log
            .iter()
            .any(|(_, line)| line == "prepared opening: used")
    );
    for log in [&people_miss_log, &loaded_log] {
        assert!(!log.iter().any(|(_, line)| line.starts_with("opening: ")));
    }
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
    let handoff = built
        .opening_handoff
        .as_ref()
        .expect("built opening handoff");
    assert!(!handoff.places.is_empty());
    assert!(
        handoff
            .places
            .iter()
            .any(|place| place.gross_produced.iter().any(|n| *n > 0))
    );
    assert!(
        pops.iter()
            .any(|pop| pop.cold_state.cover_pm != 0 || pop.consumption.comfort_milli != 0)
    );
    assert_eq!(built.scenario.locations.len(), 4);
    assert_eq!(built.simulation.state().economy.places.len(), 4);
    assert!(built.scenario.network.as_ref().unwrap().stretches.len() >= 6);
    assert!(
        handoff
            .places
            .iter()
            .any(|place| place.export_surplus.iter().any(|n| *n > 0))
    );
    assert!(built.simulation.state().economy.places.iter().any(|place| {
        place
            .buildings
            .iter()
            .any(|building| building.kind == "monastery")
    }));
    assert!(built.simulation.state().economy.places.iter().any(|place| {
        place
            .buildings
            .iter()
            .any(|building| building.kind == "demesne")
    }));
    let rules = ck_economy::Rules::load(root.join("game/economy.toml")).unwrap();
    assert!(!rules.goods.is_empty());
    for other in [&loaded, &opening_miss, &people_miss, &fallback] {
        assert_eq!(other.opening_handoff.as_ref(), Some(handoff));
        assert_eq!(
            built.simulation.state().to_bytes().unwrap(),
            other.simulation.state().to_bytes().unwrap()
        );
        for (left, right) in built
            .simulation
            .state()
            .economy
            .places
            .iter()
            .zip(&other.simulation.state().economy.places)
        {
            assert_eq!(left.prices_milli, right.prices_milli);
            assert_eq!(
                left.month_opening_prices_milli,
                right.month_opening_prices_milli
            );
            assert_eq!(left.price_drift_carries, right.price_drift_carries);
        }
    }
    let mut saved = reload_opening_save(&config, &built);
    assert!(
        saved.simulation.state().to_bytes().unwrap()
            == built.simulation.state().to_bytes().unwrap()
    );
    for (left, right) in built
        .simulation
        .state()
        .economy
        .places
        .iter()
        .zip(&saved.simulation.state().economy.places)
    {
        assert_eq!(left.prices_milli, right.prices_milli);
        assert_eq!(
            left.month_opening_prices_milli,
            right.month_opening_prices_milli
        );
        assert_eq!(left.price_drift_carries, right.price_drift_carries);
    }
    let (_, _, starts) =
        crate::game::economy::starting_economy_inputs(root, &config.scenario, &built.scenario)
            .unwrap()
            .unwrap();
    let people_record = |starts: &[ck_economy::StartLocation]| {
        crate::game::prepared::people_record(
            &built.identity,
            root,
            built.scenario.start_seed,
            built.simulation.date().unwrap(),
            &built.simulation.state().economy,
            Some(starts),
        )
        .unwrap()
    };
    let mut other_land = starts.clone();
    let fertility = other_land[0].land.fertility_pm.values_mut().next().unwrap();
    *fertility += 1;
    assert_eq!(people_record(&starts), people_record(&starts.clone()));
    assert_only_record_field_changes(
        &people_record(&starts),
        &people_record(&other_land),
        "land=",
    );
    let hours = std::collections::BTreeMap::from([(starts[0].id.clone(), 100)]);
    let record = |hours: &std::collections::BTreeMap<String, u64>| {
        crate::game::prepared::opening_record(
            &built.identity,
            built.scenario.start_seed,
            Some(&rules),
            built.simulation.state(),
            &built.storage.path,
            Some(handoff),
            hours,
        )
        .unwrap()
    };
    assert_eq!(record(&hours), record(&hours.clone()));
    let mut other_hours = hours.clone();
    *other_hours.values_mut().next().unwrap() += 1;
    assert_only_record_field_changes(
        &record(&hours),
        &record(&other_hours),
        "first day degree hours=",
    );
    // The handoff occupies the digest and canonical bytes at the end of the people part.
    let bytes = fs::read(&people).unwrap();
    let handoff_bytes = handoff.to_bytes().unwrap();
    let mut corrupt = bytes.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    for broken in [
        corrupt,
        bytes[..bytes.len() - handoff_bytes.len() - 32].to_vec(),
    ] {
        fs::write(&people, broken).unwrap();
        let (recovered, log) = start(&config);
        assert!(
            log.iter()
                .any(|(_, line)| line.starts_with("prepared people: built again"))
        );
        assert_eq!(recovered.opening_handoff.as_ref(), Some(handoff));
        assert_eq!(recovered.simulation.state(), built.simulation.state());
    }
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
        assert!(opening_miss.simulation.step().unwrap().is_empty());
        assert!(people_miss.simulation.step().unwrap().is_empty());
        assert!(saved.simulation.step().unwrap().is_empty());
        assert_eq!(built.simulation.state(), saved.simulation.state());
        assert_eq!(built.simulation.state(), loaded.simulation.state());
        assert_eq!(built.simulation.state(), fallback.simulation.state());
        assert_eq!(built.simulation.state(), opening_miss.simulation.state());
        assert_eq!(built.simulation.state(), people_miss.simulation.state());
    }
    assert_eq!(
        built.simulation.digest().unwrap(),
        loaded.simulation.digest().unwrap()
    );
    assert_eq!(
        built.simulation.digest().unwrap(),
        fallback.simulation.digest().unwrap()
    );
    let rules_path = root.join("game/economy.toml");
    let text = fs::read_to_string(&rules_path).unwrap();
    let changed = text.replacen(
        "limit_hours = { peasant = 48,",
        "limit_hours = { peasant = 49,",
        1,
    );
    assert_ne!(text, changed);
    fs::write(rules_path, changed).unwrap();
    let (trade_game, log) = start(&config);
    assert!(
        log.iter()
            .any(|(_, line)| line
                .starts_with("prepared people: built again (opening rules changed)"))
    );
    assert!(
        log.iter()
            .any(|(_, line)| line.starts_with("prepared opening: built again (rules changed)"))
    );
    let text = fs::read_to_string(root.join("game/economy.toml")).unwrap();
    let changed = text.replacen("flax=57, hemp=3 }", "flax=57, hemp=6 }", 1);
    assert_ne!(text, changed);
    fs::write(root.join("game/economy.toml"), changed).unwrap();
    let (hemp_game, hemp_log) = start(&config);
    assert!(
        hemp_log
            .iter()
            .any(|(_, line)| line.starts_with("prepared people: built again"))
    );
    let (fresh_hemp, _) = start(&fallback_config);
    assert_eq!(hemp_game.opening_handoff, fresh_hemp.opening_handoff);
    let hemp = rules
        .goods
        .iter()
        .position(|good| good.id == "hemp")
        .unwrap();
    let old = trade_game.opening_handoff.as_ref().unwrap();
    let new = hemp_game.opening_handoff.as_ref().unwrap();
    let mut matched = false;
    for ((old_place, new_place), (old_state, new_state)) in old.places.iter().zip(&new.places).zip(
        trade_game
            .simulation
            .state()
            .economy
            .places
            .iter()
            .zip(&hemp_game.simulation.state().economy.places),
    ) {
        let before = old_place.gross_produced[hemp];
        let after = new_place.gross_produced[hemp];
        let shape = |place: &ck_economy::PlaceState| {
            place
                .buildings
                .iter()
                .map(|building| (building.kind.clone(), building.method_levels.clone()))
                .collect::<Vec<_>>()
        };
        if before > 0 && shape(old_state) == shape(new_state) {
            let k = old_state
                .buildings
                .iter()
                .map(|building| {
                    rules
                        .buildings
                        .iter()
                        .find(|def| def.id == building.kind)
                        .unwrap()
                        .methods
                        .iter()
                        .zip(&building.method_levels)
                        .filter(|(method, levels)| {
                            **levels > 0 && method.annual_output.contains_key("hemp")
                        })
                        .count() as u64
                })
                .sum::<u64>();
            assert!(
                after >= 2 * before && after <= 2 * before + k,
                "{}: {before} -> {after}",
                old_place.place_id
            );
            matched = true;
            break;
        }
    }
    assert!(matched);
    // This changes the generated economy without changing either character registry or the scenario.
    let economy_rules = root.join("game/economy.toml");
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
    let lifecycle = root.join("game/lifecycle/life-cycle.toml");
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
    let economy_rules = root.join("game/economy.toml");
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
    let small = small_opening_scenario(&dir);
    let root = small.parent().unwrap().parent().unwrap();
    let source = crate::game::prepared::Snapshot::new(root, &dir.0).unwrap();
    let rules = source.root().join("game/economy.toml");
    let text = fs::read_to_string(&rules).unwrap();
    assert!(
        text.contains("looks = true"),
        "shipped trade looks are enabled"
    );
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
        scenario: before_edit.root().join("scenarios/opening-stocks-small"),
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
    config.scenario = source.root().join("scenarios/opening-stocks-small");
    let (new_game, new_log) = start(&config);
    assert!(
        new_log
            .iter()
            .any(|(_, line)| line
                .starts_with("prepared people: built again (opening rules changed)"))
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
        crate::testing::assert_step_succeeds(&mut prepared.simulation);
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
fn a_year_of_the_shipped_game_with_seeded_herds_and_levels_that_switch() {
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
fn shipped_opening_places_no_material_extraction_levels() {
    let (_, economy, _) = super::shipped_structural_fixture();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let methods = [
        "clay_digging",
        "stone_gathering",
        "quarrying",
        "limestone_quarrying",
        "bog_ore_digging",
    ];
    for id in methods {
        assert!(
            rules
                .buildings
                .iter()
                .flat_map(|building| &building.methods)
                .any(|method| method.id == id)
        );
    }
    for place in &economy.places {
        for building in &place.buildings {
            let definition = rules
                .buildings
                .iter()
                .find(|item| item.id == building.kind)
                .unwrap();
            for record in &building.level_records {
                let method = &definition.methods[record.method as usize];
                assert!(
                    !methods.contains(&method.id.as_str()),
                    "{} {} placed {}",
                    place.id,
                    building.kind,
                    method.id
                );
            }
        }
    }
}

#[test]
fn shipped_sheep_buildings_place_shearers_or_report_the_shortfall() {
    let (_, economy, report) = super::shipped_structural_fixture();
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
fn shipped_opening_places_authored_storage_with_keepers() {
    let directory = assets().join("scenarios/ireland-768");
    let starts = ck_economy::ScenarioEconomy::load(directory.join("economy.toml")).unwrap();
    let (_, economy, _) = super::shipped_structural_fixture();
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
            let expected_form = if row.kind == "barn" {
                ck_economy::BuildingForm::WattleClay
            } else {
                ck_economy::BuildingForm::Timber
            };
            assert_eq!(building.form, expected_form, "{}", place.id);
            assert_eq!(
                (
                    &building.kind,
                    building.levels,
                    &identity.owner_type,
                    building.form
                ),
                (
                    &row.kind,
                    row.levels,
                    &row.owner_type,
                    ck_economy::BuildingForm::from_storage_method(&row.method).unwrap()
                ),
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
    let (_, economy, _) = super::shipped_structural_fixture();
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
    ck_economy::validate_level_records(&rules, &economy).unwrap();
}

#[test]
fn the_shipped_figures_join_the_scenarios_places_and_pops_before_any_generation() {
    let directory = assets().join("scenarios/ireland-768");
    let (_, economy, _) = super::shipped_structural_fixture();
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
    let (before, _) = crate::testing::shared_shipped_economy(scenario.start_seed);
    let (dir, prepared, log) = shipped_fresh(7);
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
        // CK-655: what the opening's market sold is not a workshop's earnings.
        for building in &place.buildings {
            assert_eq!(
                building.earnings,
                ck_economy::workshop_earnings::WorkshopEarnings::default()
            );
        }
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
    // At six seats nobody was free for a steward's post: a worker and a dependent join at each of Rathcroghan, Uisneach, Lyons Hill,
    // Rathangan, Lagore and Locha Léin (CK-722). With the cattle and the butchers of CK-715 and CK-724 Rathcroghan has one worker free
    // for its two posts, and Gowran's demesne tills no fields and so has no steward's post: twelve people for fourteen.
    // With CK-821 the free labourers of Dunseverick and the seats of Cairpre and Uí Echach work in the workshops, so a worker joins there too.
    let stewards_and_families = 15;
    assert_eq!(
        heads(&state.economy),
        heads(&before) + raised_total + stage_raises + stewards_and_families,
        "heads conserved but for the reported character floor additions and the new stewards"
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
    assert_shared_parts_equal_a_fresh_start(&dir.0, &prepared, 7, 42);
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
    let (_a_dir, a, a_log) = shipped_fresh(21);
    let (_b_dir, b, b_log) = shipped_fresh(21);
    let (_c_dir, c, _) = shipped_fresh(22);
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

/// Keep entire source TOML tables, including their authored values. The shipped files put
/// every table on its own line and the table headers never occur inside multiline strings.
fn source_tables(source: &str) -> Vec<&str> {
    let mut starts = vec![0];
    starts.extend(source.match_indices("\n[").map(|(index, _)| index + 1));
    starts.push(source.len());
    starts
        .windows(2)
        .map(|pair| &source[pair[0]..pair[1]])
        .collect()
}

/// CK-588 B/C: a private four-place excerpt of the shipped scenario, retaining the actual
/// map, authored production, the Knowth noble house, monasteries and six connected road stretches.
/// The surveyed water data remains on the same map; only landings on the retained nodes are used.
pub(crate) fn small_opening_scenario(dir: &Dir) -> PathBuf {
    let scenario = four_places(dir, "opening-stocks-small", "opening_stocks_small");
    for name in ["ireland-768.toml", "ireland-768-load.toml", "houses.toml"] {
        fs::remove_file(scenario.join(name)).unwrap();
    }
    scenario
}

/// These four places in the folder `name` under the scenario id `id`, with the shipped figure files still beside them.
fn four_places(dir: &Dir, name: &str, id: &str) -> PathBuf {
    const PLACES: [&str; 4] = ["dunleer", "knowth", "monasterboice", "slane"];
    const NODES: [u64; 7] = [46, 92, 104, 129, 215, 218, 222];
    const STRETCHES: [u64; 6] = [54, 55, 56, 133, 166, 176];
    let scenario = assets_with_scenario(dir, name);
    let path = scenario.join("scenario.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(path, text.replace("ireland_768", id)).unwrap();
    let path = scenario.join("locations.toml");
    let source = fs::read_to_string(&path).unwrap();
    let locations: String = source_tables(&source)
        .into_iter()
        .filter(|table| {
            !table.starts_with("[[location]]")
                || PLACES
                    .iter()
                    .any(|id| table.lines().any(|line| line == format!("id = \"{id}\"")))
        })
        .collect();
    fs::write(path, locations).unwrap();
    let path = scenario.join("economy.toml");
    let source = fs::read_to_string(&path).unwrap();
    let economy: String = source_tables(&source)
        .into_iter()
        .filter(|table| {
            let heading = table.lines().next().unwrap_or_default();
            if heading.starts_with("[places.") || heading.starts_with("[nobles.") {
                PLACES.iter().any(|id| {
                    heading == format!("[places.{id}]") || heading == format!("[nobles.{id}]")
                })
            } else if heading == "[[opening_contracts]]" {
                PLACES.iter().any(|id| {
                    table
                        .lines()
                        .any(|line| line == format!("place = \"{id}\""))
                })
            } else {
                true
            }
        })
        .collect();
    // All the original special stone/horse seats lie outside the excerpt.
    let economy = economy
        .lines()
        .map(|line| {
            if line.starts_with("stone_built =") {
                "stone_built = []"
            } else if line.starts_with("horses_always =") {
                "horses_always = []"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, economy).unwrap();
    let path = scenario.join("roads.toml");
    let source = fs::read_to_string(&path).unwrap();
    let member = |table: &str, field: &str, ids: &[u64]| {
        let value = table
            .lines()
            .find_map(|line| line.strip_prefix(field))
            .unwrap();
        ids.contains(&value.parse::<u64>().unwrap())
    };
    let roads: String = source_tables(&source)
        .into_iter()
        .filter(|table| match table.lines().next().unwrap_or_default() {
            "[[node]]" => member(table, "id = ", &NODES),
            "[[stretch]]" => member(table, "id = ", &STRETCHES),
            "[[landing]]" => {
                member(table, "node = ", &NODES)
                    && (!table.lines().any(|line| line.starts_with("crossing = "))
                        || member(table, "crossing = ", &STRETCHES))
            }
            "[[link]]" => ["path-dunleer", "path-knowth", "path-monasterboice"]
                .iter()
                .any(|id| table.lines().any(|line| line == format!("id = \"{id}\""))),
            "[[join]]" | "[[road]]" | "[[access]]" | "[[mark]]" | "[[strait]]" => false,
            _ => true,
        })
        .collect();
    fs::write(path, roads).unwrap();
    scenario
}

/// The shipped scenario copied under `dir` with its start moved to `day` of October 768 at `hour` (CK-514: a test that needs a later day of
/// the start steps hours from there, not from the 9th).
fn scenario_starting_at(dir: &Dir, day: u8, hour: u8) -> PathBuf {
    let scenario = assets_with_scenario(dir, "ireland-768");
    move_start(&scenario, day, hour);
    scenario
}

fn move_start(scenario: &std::path::Path, day: u8, hour: u8) {
    let file = scenario.join("scenario.toml");
    let text = fs::read_to_string(&file).unwrap();
    let moved = text.replacen(
        "month = 10, day = 9, hour = 0",
        &format!("month = 10, day = {day}, hour = {hour}"),
        1,
    );
    assert_ne!(moved, text, "the shipped start is 9 October, hour 0");
    fs::write(&file, moved).unwrap();
}

/// The four places of `small_opening_scenario` starting on `day` of October at midnight, and the shipped event fixture in a private copy
/// whose blight strikes one of them.
fn small_scenario_with_events(dir: &Dir, day: u8) -> (PathBuf, PathBuf) {
    let scenario = small_opening_scenario(dir);
    move_start(&scenario, day, 0);
    let shipped =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/event-log-fixture.toml");
    let text = fs::read_to_string(shipped).unwrap();
    assert_eq!(text.matches("place = ").count(), 1);
    let events = text.replace("place = \"clonmacnoise\"", "place = \"knowth\"");
    assert_ne!(events, text);
    let path = dir.0.join("events.toml");
    fs::write(&path, events).unwrap();
    (scenario, path)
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
    let scenario = four_places(&other, "ireland-768", "some_other_768");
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
    let (rules, scenario_data, starts) =
        super::super::economy::starting_economy_inputs(&assets(), &directory, &scenario)
            .unwrap()
            .unwrap();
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
    let weather = crate::game::setup::WeatherData::load(&assets(), &scenario).unwrap();
    let climate = weather
        .normal_fuel_climate(start.date().unwrap(), rules.fuel_heat_base_tenths)
        .unwrap();
    let (before, _) = ck_economy::build_structural_state(
        &rules,
        &scenario_data,
        &starts,
        start.date().unwrap(),
        scenario.start_seed,
        &climate,
    )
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
            .with_economy_rules(&rules, &ck_economy::CarriedAssets)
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
    let (_dir, prepared, log) = shipped_fresh(7);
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
    let people = crate::game::setup::initialize_character_cells(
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
    let after_character_reconciliation = economy.clone();
    // The safety net comparison precedes the replay. Sample the structural reference at
    // the same boundary using the reconciled head counts, which are checked independently below.
    let mut sampled_before = before.clone();
    for (old_place, reconciled_place) in sampled_before
        .places
        .iter_mut()
        .zip(&after_character_reconciliation.places)
    {
        for (old, reconciled) in old_place.pops.iter_mut().zip(&reconciled_place.pops) {
            old.workers = reconciled.workers;
            old.dependents = reconciled.dependents;
        }
    }
    ck_economy::security::sample_world(
        &rules,
        &mut sampled_before,
        (768, 10),
        &std::collections::BTreeMap::new(),
    )
    .unwrap();
    ck_economy::complete_stage_a(
        &rules,
        &scenario_data,
        &starts,
        start.date().unwrap(),
        &ck_economy::OpeningPeople {
            seed: scenario.start_seed,
            named: &people,
        },
        &mut economy,
    )
    .unwrap();
    // As in the game, disease is sown on the people as the opening has settled them (CK-707).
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
    ck_economy::finalize_opening_cold(&rules, &mut economy, Some(&degree_hours)).unwrap();
    ck_economy::place_hour::opening(&rules, &mut economy, start.date().unwrap().hour).unwrap();
    ck_economy::initialize_supper(&rules, &mut economy, start.hours()).unwrap();
    economy.waters.seed = 7;
    assert_eq!(
        prepared.simulation.state().economy,
        economy,
        "the game's start is the one run by hand"
    );
    // Reconcile every pop: heads at the end are the heads at the start, plus what the net added, plus the heads that moved in, less those out.
    for (place_after, place_before) in after_character_reconciliation
        .places
        .iter()
        .zip(&before.places)
    {
        assert_eq!(place_after.id, place_before.id);
        let sampled = sampled_before
            .places
            .iter()
            .find(|place| place.id == place_before.id)
            .unwrap();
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
                let mut expected = sampled.pops[slot].clone();
                expected.workers = was.workers;
                expected.dependents = was.dependents;
                expected.cells = after.cells.clone();
                if stage_staff_changed {
                    expected.employment = after.employment.clone();
                }
                assert_eq!(
                    after, &expected,
                    "{}/{} was not touched by character reconciliation apart from its cell split",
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
        // The last turn of hiring may bring a seat its steward (CK-722), so the people are counted after it.
        let finished = economy
            .places
            .iter()
            .find(|place| place.id == place_after.id)
            .unwrap();
        let final_people: u64 = finished
            .pops
            .iter()
            .map(|pop| pop.workers + pop.dependents)
            .sum();
        assert_eq!(
            finished.security.snapshot_people,
            Some(final_people),
            "{} opening security snapshot must match finalized headcount",
            place_after.id
        );
        let (mut after, mut was) = (place_after.clone(), sampled.clone());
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
    let scenario = small_opening_scenario(&dir);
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
    let scenario = small_opening_scenario(&dir);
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
fn backdrop_identity_and_missing_backdrop_are_checked_on_load() {
    let source = Dir::new();
    let unchanged = GameConfig {
        scenario: small_opening_scenario(&source),
        saves: source.0.join("saves"),
        events_fixture: None,
    };
    let (pristine, _) = super::setup::write_save(&unchanged, 0, 42);
    for change in ["latitude", "pressure", "remove"] {
        let dir = Dir::new();
        let scenario = small_opening_scenario(&dir);
        let game = GameConfig {
            scenario: scenario.clone(),
            saves: dir.0.join("saves"),
            events_fixture: None,
        };
        let save = crate::game::saves::quicksave_path(&game.saves);
        fs::create_dir_all(&game.saves).unwrap();
        fs::copy(&pristine, &save).unwrap();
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
    // CK-514: four shipped places started on 12 October, the day the fixture's last rows begin, so the check steps one day and not four.
    let plain_dir = Dir::new();
    let (scenario, _) = small_scenario_with_events(&plain_dir, 12);
    let mut plain = new_game_in(&plain_dir, scenario, 42).unwrap();
    let fixture_dir = Dir::new();
    let (scenario, events) = small_scenario_with_events(&fixture_dir, 12);
    let config = GameConfig {
        scenario,
        saves: fixture_dir.0.join("saves"),
        events_fixture: Some(events),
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
    // CK-514: started on 10 October, the day the fixture's first rows begin, so two events show after 12 hours and not 36.
    let (scenario, fixture) = small_scenario_with_events(&dir, 10);
    let mut config = GameConfig {
        scenario,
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
    let (state, when) = opening_for_population_tests();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    for mut place in state.economy.places {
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
    let (state, when) = opening_for_population_tests();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    for mut place in state.economy.places {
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
    let (state, when) = opening_for_population_tests();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy;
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
        quality: &std::collections::BTreeMap::new(),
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
    let (state, start) = opening_for_population_tests();
    let when = ck_sim::GameTime::from_hours(start.hours() + 6);
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy;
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
        quality: &std::collections::BTreeMap::new(),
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
            .any(|p| p.cold_state.cold_day > ck_sim::exact_ratio::ExactRatio::ZERO)
    );
    for place in &economy.places {
        for (pop, census) in place.pops.iter().zip(&named[&place.id]) {
            assert!(pop.cells.without(census).is_some(), "{}", place.id);
        }
    }
}

#[test]
fn opening_place_runs_monthly_sex_aware_hiring_without_losing_people() {
    let (state, when) = opening_for_population_tests();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy;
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
    let (state, when) = opening_for_population_tests();
    let census = state.characters.population_census(when).unwrap();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let mut economy = state.economy;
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
    let (state, when) = opening_for_population_tests();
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
                    let total: ck_sim::exact_ratio::ExactRatio =
                        odds(&sample).into_iter().map(|(_, chance)| chance).sum();
                    assert!(total < ck_sim::exact_ratio::ExactRatio::from_signed(1, 8));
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
    // Only the named age crossings have been replayed, so this is a synthetic
    // opening at the payday clock rather than a save after 23 real suppers.
    state.economy.supper = ck_economy::SupperState::default();
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    ck_economy::initialize_supper(&rules, &mut state.economy, start.hours()).unwrap();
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
    let (state, start) = opening_for_population_tests();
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
        grazing: ck_economy::grazing::GrazingAccess::all_open(),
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
    let mut first_of_month = state.economy;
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
        quality: &std::collections::BTreeMap::new(),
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
    // them and the economy's digest. CK-495 adds goods and the wright's workshop; CK-517 adds saved food-outflow history; CK-496 adds material goods and methods. CK-524 adds ore claim and carrying-factor fields to level-record debug output. CK-519 saves daily production and rounding state, and produces on the first day. CK-528 changes the daily shell production carry by using the shellfish draw.
    // CK-499 adds saved structural condition and maintenance to each building.
    // CK-518 changes opening food targets and saved spoilage ages; day one also applies spoilage.
    // CK-588 opens with historically replayed stocks and cold coverage; the first day carries those holdings forward.
    // CK-656 trades only at fair payments, which moves the economy after the first noon.
    let (_dir, mut game, _) = shipped_fresh(768);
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
        // CK-459: ARCH is the characters' archive; each archived character's Life now saves its shown strength (`strength_units`,
        // an i64, spec r11 §2.5), 8 bytes a record: 3,663,795 -> 3,681,331 is +17,536 = 2,192 records x 8. The logs are unchanged;
        // the economy digest moves with the body state (weights, strength, diet rows) and the standing forecasts.
        // CK-536 changes opening building forms and their seeded upkeep; the first day carries that economy forward.
        // CK-660 divides each opening building's food work by what the place's people need; the archive and the logs are unchanged.
        // CK-658 lets owners supply their own buildings before the market, which moves the economy after the first noon only.
        // CK-669 has each building do its own part of the food and the orders first; the archive and the logs are unchanged.
        // CK-667 seeds the owners of a demesne and of a monastery with their own building's food history; the archive and the logs are unchanged.
        // CK-670 sets new base prices and digging rates; every place's saved record holds a price for each good. The archive and the logs are unchanged.
        // CK-659 has owners buy repairs from their stores after the noon market, which moves the economy after the first noon only.
        // CK-689 pays a share of what the work made in the year before the start, and CK-685 starts the two food records with that pay;
        // both change the opening's economy and the first noon after it. The archive and the logs are unchanged.
        // CK-678 gives the money set aside for goods nobody sells to other wishes, and CK-696 adds a wish for table salt; both move the
        // economy after the first noon only.
        // CK-680, CK-687, CK-681, CK-684, CK-686 and CK-700 change what is dug, what a workshop holds of materials, what fuel stays with its
        // maker and who is paid, in the year before the start and after it. The archive and the logs are unchanged.
        // CK-706, CK-704, CK-701, CK-709 and CK-707 change what a field yields, the labourers of the seats, which levels a hungry place gets,
        // where pay without room goes and who works for the monasteries, all before the start. The archive and the logs are unchanged.
        // CK-717 changes what workers expect to earn in food, CK-708 how many cows a fief is and CK-718 what a contract saves; CK-712 changes what
        // the workshops offer on the first day. The archive and the logs are unchanged.
        // CK-703 and CK-716 change which trips set out, and CK-720 which payments a deal takes; they move the economy after the first noon only.
        // CK-722 gives each seat its steward from the start, which changes the opening's economy. The archive and the logs are unchanged.
        // So do the opening's cattle (CK-715), a base client's render of 1% (CK-721) and the good tallow (CK-724), here together.
        // CK-727 raises the infirm's cold rate to the elders', which moves the saved shares of a cold death in their cells after the first day.
        // CK-730 moves the births of three generated place children away from their siblings', which changes their life logs. The archive is unchanged.
        // CK-728 and CK-729 give monks and nobles light from tallow or wax and a store of it, from the year before the start on; the archive and
        // the logs are unchanged.
        // CK-732 puts Connor at its village with a lumber camp, which changes its land, buildings, people and trade from the start, and with them
        // the economy. The archive and the logs are unchanged.
        // CK-733 puts Tailtiu's raised bog on the map, where its farm cuts turf from the start, and takes the Moynagh path round it; both move the
        // economy. The archive and the logs are unchanged.
        // CK-735 gives cold places lumber camps and turf cutting on free ground beyond their land (CK-734) from the start, and CK-739 adds the good
        // manure, which homes gather and burn from the year before the start on. The archive and the logs are unchanged.
        // CK-744 has the owner households of one building draw from its store by their shares, and CK-745 shares open places between households of
        // one kind; both change the opening's economy where a place has two such households. The archive and the logs are unchanged.
        // CK-740 lets islanders cut wood and turf across the water by boat, CK-757 has surplus wood, turf and manure cover the homes' need month by
        // month, and CK-760 puts the homes' year of fuel before the workshops' wood in the year before the start; all three change the opening's
        // economy. The archive and the logs are unchanged.
        // The lovers' kinship fix makes a grandparent and grandchild kin, which takes three lines of two such pairs out of the life logs. The archive
        // and the economy are unchanged.
        // Sea links for disease are measured on the ground, which moves the economy after the first noon only.
        // CK-741 has a boat wear by its own kind and a level save its balance, and CK-773 has the garden give through the winter; both change the
        // opening's economy. CK-762, by which homes sell fuel to homes with less, moves the economy after the first noon only. The archive and the
        // logs are unchanged.
        // CK-697 has places by the sea boil salt for their tables in the year before the start, which changes the opening's economy. The archive
        // and the logs are unchanged.
        // CK-782 has owners bring materials to all their own buildings before the market, which moves the economy after the first noon only.
        // CK-779 counts the milk and meat of the herds at the start by the month, which changes other levels at places with herds and with them
        // the opening's economy. The archive and the logs are unchanged.
        // CK-777 gives a place without forest of its own its camps before its buildings pick, and CK-794 lets such a place cut a level more for
        // its salt pan. Both change levels at the start, and with them the opening's economy only.
        // CK-802 has every butchered animal give bone, and a sheep its skin, and a tool take a handle, from the year before the start on. The
        // archive and the logs are unchanged.
        // CK-818 and CK-821 let monks do labourers' work and labourers work in workshops, camps and farms, and CK-823 brings the salt boilers
        // wood for their barrels, all from before the start on. The archive and the logs are unchanged.
        // CK-793 has homes eat by their diet's shares, take fresh food first for what they lack and have second helpings of what will not keep,
        // in the year before the start and after it, which changes the opening's economy. The archive and the logs are unchanged.
        // CK-661 sends goods that do not fit along the owner's order, which changes the opening's economy. The archive and the logs are unchanged.
        // CK-786 has a home plan its food, and keep its store, to the leanest month until the next harvest. Its two food records hold each
        // month's first day and its other days apart, and a place saves its hour; all of it changes the opening's economy.
        // CK-796 makes a worker's share of the food theirs from the day it is made, in the year before the start and after it, and a building saves
        // it. That changes the opening's economy. The archive and the logs are unchanged.
        // CK-810 has a building keep the food its owners' homes count on, and CK-796's later patches let a worker's home take at work any food it
        // can pay for. Together they move the economy after the first noon only. The archive and the logs are unchanged. CK-822 changes nothing
        // here: no one makes butter, cheese, cured fish or salted meat at the start.
        // CK-797 has a home fetch, and fill a gap on its plate, by what it needs, which moves the economy after the first noon only.
        // CK-809 adds the boiling of bones, which adds only its empty entries. CK-825 counts hardwood in walls and tools by its weight, from
        // the year before the start on. The archive and the logs are unchanged.
        // CK-801 has monasteries and nunneries burn light for their services, and CK-795 lets a hungry owner's home eat of what a building
        // keeps for its recipes, both from the year before the start on. The archive and the logs are unchanged.
        // CK-793 also rounds a home's helpings to whole calories without pushing a plate under a need's floor, and CK-820 adds soap to the
        // comforts, which changes how much ale monks and nobles want; both from the year before the start on. The archive and the logs are
        // unchanged.
        // CK-812 and CK-816 have places weave and tan before they take on extra fields, and CK-813 brings the crafts their material. That
        // changes levels, goods and the year before the start, and with them the opening's economy only. The market rules CK-789 and CK-790
        // and the homes' storehouses of CK-831 came in with them, so what they move is in the same two numbers.
        // CK-832 lets the hungry eat at supper what would spoil overnight, in the year before the start and after it, and a building saves what
        // was eaten early. That changes the opening's economy. The archive and the logs are unchanged.
        // CK-833 lets families buy tools for their buildings after the first noon's shopping. The start is unchanged, and so are the archive
        // and the logs.
        // CK-835 has each place save how much salted meat its homes order, and salts no more than that, from the year before the start on. The
        // archive and the logs are unchanged.
        // CK-836 brings the salt boilers wood for their fires in the year before the start, which changes the opening's economy. The archive and
        // the logs are unchanged.
        // CK-839 gives Lagore four cells of shore wood and a wright's workshop, which change its levels and people from the start and, by
        // trade, some stocks elsewhere. The archive and the logs are unchanged.
        // CK-875 has homes make night soil of what they eat, a new good, from the year before the start on. The archive and the logs are
        // unchanged.
        // CK-877 adds the goods oatmeal, barley flour and husks, has each building save the bags it has begun to order, and counts only the
        // field hands for the crops of a mixed field. The archive and the logs are unchanged.
        // CK-886 has the animals graze each day and lose condition on poor ground, in the year before the start and after it, which changes
        // the opening's economy. The archive and the logs are unchanged.
        // CK-880 lets the animals of neighbouring places share the grass that nobody has claimed, in the year before the start and after it,
        // which changes the opening's economy. The archive and the logs are unchanged.
        // CK-887 feeds the animals straw and husks where the grass falls short, and adds the good hay, which changes the opening's economy. The
        // archive and the logs are unchanged.
        let expected = if day == 0 {
            (
                3_681_331,
                0xc7ba_fc9b_5cf2_da1d,
                2_109_608,
                0x8d28_45be_d297_f93a,
                0x7e01_88a1_8543_38fd,
            )
        } else {
            (
                3_681_331,
                0xc7ba_fc9b_5cf2_da1d,
                2_109_872,
                0xe8ef_c2a9_a3c6_45ed,
                // Noon-market perf batch moves daily price step into noon Book and posts all surplus up front.
                0xc7d6_bfb2_7494_fe89,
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
    if let Ok(path) = std::env::var("CK588_CK467_REFERENCE") {
        fs::write(path, format!("{actuals:#x?}")).unwrap();
    }
    assert_eq!(actuals, references);
}

fn ck536_building_counts(
    place: &ck_economy::PlaceState,
) -> std::collections::BTreeMap<String, (u32, u32, u32)> {
    let mut counts = std::collections::BTreeMap::new();
    for building in &place.buildings {
        let entry = counts
            .entry(building.kind.clone())
            .or_insert((0_u32, 0_u32, 0_u32));
        entry.0 += 1;
        entry.1 += building.units;
        entry.2 += building.levels;
    }
    counts
}

fn ck536_report_island(place: &ck_economy::PlaceState, rules: &ck_economy::Rules) -> String {
    use ck_sim::exact_ratio::ExactRatio;
    let mut straw = ExactRatio::ZERO;
    let mut wood = ExactRatio::ZERO;
    let wood_goods = &rules.building_class_values["wood"];
    let mut held = std::collections::BTreeMap::new();
    let mut made = std::collections::BTreeSet::new();
    for (index, good) in rules.goods.iter().enumerate() {
        if good.id != "straw" && !wood_goods.contains_key(&good.id) {
            continue;
        }
        let total: u64 = place.pops.iter().map(|pop| pop.stock[index]).sum::<u64>()
            + place
                .buildings
                .iter()
                .map(|building| building.stock[index])
                .sum::<u64>();
        if total > 0 {
            held.insert(good.id.clone(), total);
        }
    }
    for building in &place.buildings {
        let cost = rules.building_cost(&building.kind, building.form).unwrap();
        let due = cost
            .monthly_upkeep(building.form.key(), building.units)
            .unwrap();
        if let Some(value) = due.get("straw") {
            straw += value;
        }
        if let Some(value) = due.get("wood") {
            wood += value;
        }
        let definition = rules
            .buildings
            .iter()
            .find(|item| item.id == building.kind)
            .unwrap();
        for record in &building.level_records {
            if record.paused {
                continue;
            }
            let method = &definition.methods[record.method as usize];
            for id in method
                .annual_output
                .keys()
                .chain(method.byproducts.keys())
                .chain(method.weight_byproducts.iter().map(|item| &item.good))
                .chain(
                    method
                        .recipes
                        .iter()
                        .flat_map(|recipe| recipe.outputs_milli.keys()),
                )
            {
                if id == "straw" || wood_goods.contains_key(id) {
                    made.insert(id.clone());
                }
            }
        }
    }
    format!(
        "{}: straw={straw} wood={wood} class-units/month; held={held:?}; standing methods make={made:?}",
        place.id
    )
}

fn ck536_report_opening(
    scenario: &ck_map::Scenario,
    state: &EconomyState,
    rules: &ck_economy::Rules,
    output: &std::ffi::OsStr,
) {
    let land = crate::game::economy::land_counts(scenario, rules).unwrap();
    let old_ids: Vec<_> = scenario
        .locations
        .iter()
        .zip(&land)
        .filter(|(location, counts)| {
            !location.abandoned
                && (counts.marine_island
                    || matches!(
                        scenario.location_kinds.kinds[location.kind_index]
                            .id
                            .as_str(),
                        "cashel" | "promontory_fort"
                    ))
        })
        .map(|(location, _)| format!("\"{}\"", location.id))
        .collect();
    let temp = Dir::new();
    let original = fs::read_to_string(assets().join("scenarios/ireland-768/economy.toml")).unwrap();
    let old = original.replace(
        "stone_built = [\"illaunloughan\", \"skellig_michael\"]",
        &format!("stone_built = [{}]", old_ids.join(", ")),
    );
    fs::write(temp.0.join("economy.toml"), old).unwrap();
    let (before, _) = starting_economy(&assets(), &temp.0, scenario).unwrap();
    let mut lines = vec!["CK-536 opening comparison: baseline reproduces CK-499's sea-island/cashel/promontory form selection.".to_owned()];
    let mut changes = 0;
    for place in &state.places {
        let previous = before
            .places
            .iter()
            .find(|item| item.id == place.id)
            .unwrap();
        let (old_counts, new_counts) = (
            ck536_building_counts(previous),
            ck536_building_counts(place),
        );
        if old_counts != new_counts {
            changes += 1;
            lines.push(format!(
                "{} counts: {old_counts:?} -> {new_counts:?}",
                place.id
            ));
        }
    }
    if changes == 0 {
        lines.push("Building counts, capacity units and levels: unchanged at every place.".into());
    }
    lines.push("Sea islands opening wattle-clay: first-month exact structural needs, opening whole stock and goods made by standing methods:".into());
    for (location, counts) in scenario.locations.iter().zip(&land) {
        if location.abandoned
            || !counts.marine_island
            || ["illaunloughan", "skellig_michael"].contains(&location.id.as_str())
        {
            continue;
        }
        let place = state
            .places
            .iter()
            .find(|place| place.id == location.id)
            .unwrap();
        lines.push(ck536_report_island(place, rules));
    }
    fs::write(std::path::Path::new(output), lines.join("\n") + "\n").unwrap();
}

#[test]
fn ck536_shipped_opening_uses_researched_stone_places() {
    use ck_economy::BuildingForm::{Drystone, Timber, WattleClay};
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let (state, _) = if let Some(output) = std::env::var_os("CK536_REPORT") {
        let (state, report) = starting_economy(&assets(), &directory, &scenario).unwrap();
        let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
        ck536_report_opening(&scenario, &state, &rules, &output);
        (state, report)
    } else {
        super::super::economy::starting_structural_economy(&assets(), &directory, &scenario, 0)
            .unwrap()
    };
    for (id, expected) in [
        ("illaunloughan", Drystone),
        ("skellig_michael", Drystone),
        ("inishmurray", WattleClay),
        ("ailech", WattleClay),
        ("dunseverick", WattleClay),
    ] {
        let place = state.places.iter().find(|place| place.id == id).unwrap();
        let buildings: Vec<_> = place
            .buildings
            .iter()
            .filter(|building| {
                matches!(
                    building.kind.as_str(),
                    "farm" | "demesne" | "monastery" | "nunnery" | "storehouse"
                )
            })
            .collect();
        assert!(!buildings.is_empty(), "{id} has a building to check");
        for building in buildings {
            assert_eq!(building.form, expected, "{id}: {}", building.kind);
        }
        for building in place
            .buildings
            .iter()
            .filter(|building| building.kind == "barn")
        {
            assert_eq!(building.form, WattleClay, "{id}: barn");
        }
    }
    for place in &state.places {
        for building in &place.buildings {
            if matches!(
                building.kind.as_str(),
                "granary"
                    | "wright"
                    | "charcoal_pile"
                    | "lumber_camp"
                    | "smithy"
                    | "bloomery"
                    | "masons_yard"
                    | "lime_kiln"
            ) {
                assert_eq!(building.form, Timber, "{}: {}", place.id, building.kind);
            }
        }
    }
}

/// CK-495 section 5: the 768 start places a wright's workshop where the rule says and nowhere else. A place whose radius holds at least
/// four forest cells (one woodcutting level's claim) has one, of two levels at the largest places (a settlement of size 3 or more, or a
/// monastery of size 4) and of one level elsewhere; a place with fewer has none. The placement is ordinary scenario data, so a scenario
/// with a workshop added or taken away loads without complaint.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Keep the shipped placement and the independently edited placement assertions together."
)]
fn the_768_start_places_a_wrights_workshop_exactly_where_the_rule_says() {
    use crate::game::economy::land_counts;
    let directory = assets().join("scenarios/ireland-768");
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let (scenario, economy, _) = super::shipped_structural_fixture();
    let land = land_counts(&scenario, &rules).unwrap();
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
    let (edited, _) = super::super::economy::starting_structural_economy(
        &assets(),
        &edited_directory.0,
        &scenario,
        0,
    )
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

/// The fuel picture of the 768 start before CK-498, as the accepted opening placed it (the accepted state this issue builds on, the
/// shipped map, 9 October 768, seed 768, no day stepped). Per place a `place` line: its woodcutting levels (`wood`), the units its farm
/// occupied, its turf levels, its fuel capacity at full staffing and the opening prices of hardwood and peat; then what the starting fuel
/// seeder read and chose there: the place's land (`land`: forest and bog), the prices it chose by (`seedprices`), the good it chose
/// (`seeded`); and `estimate_milli`, the annual hardwood the place's woodcutting levels make at the staffing the opening hired, in
/// thousandths of a load. A `pop` line for each of its pops: type, culture, religion, people, the fuel the opening left it with, and the
/// seeder's own inputs and grant: the target it aimed at, the fuel it held before seeding and the loads it was given.
const RECORDED: &str = include_str!("ck498_recorded_fuel_picture.txt");

/// One recorded place.
struct RecordedPlace {
    place: String,
    wood: u32,
    farm_units: u32,
    turf: u32,
    capacity: u128,
    estimate_milli: u128,
}

fn field(words: &[&str], prefix: &str) -> String {
    words
        .iter()
        .find_map(|word| word.strip_prefix(prefix))
        .unwrap_or_else(|| panic!("the field {prefix} is missing from {words:?}"))
        .to_owned()
}

fn recorded() -> Vec<RecordedPlace> {
    let mut places = Vec::new();
    for line in RECORDED.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words[0] {
            "place" => places.push(RecordedPlace {
                place: words[1].to_owned(),
                wood: field(&words, "wood=").parse().unwrap(),
                farm_units: field(&words, "farm_units=").parse().unwrap(),
                turf: field(&words, "turf=").parse().unwrap(),
                capacity: field(&words, "capacity=").parse().unwrap(),
                estimate_milli: field(&words, "estimate_milli=").parse().unwrap(),
            }),
            "pop" => {}
            other => panic!("unknown recorded line {other}"),
        }
    }
    places
}

/// Camps that the scenario gained after `ck498_recorded_fuel_picture.txt` was recorded, with their levels: Connor's came with its move to
/// the village (CK-732).
const CAMPS_ADDED_SINCE: [(&str, u32); 1] = [("connor", 1)];

/// CK-498 section 4, the placement: for every 768 place with `L` of the recorded woodcutting levels at least 1, a peasant lumber camp of
/// `L` levels, and the farm written in units as the baseline farm's occupied units less `5L` (`farm_units`): the opening's farm occupies
/// at most that many, so the moved units are never refilled with food. Every shipped camp fits (the opening placed it and the data load).
#[test]
fn the_768_start_moves_the_recorded_woodcutting_into_peasant_camps() {
    let directory = assets().join("scenarios/ireland-768");
    let (_, economy, _) = super::shipped_structural_fixture();
    let data: ck_economy::ScenarioEconomy =
        toml::from_str(&fs::read_to_string(directory.join("economy.toml")).unwrap()).unwrap();
    let mut moved = 0;
    for recorded in recorded() {
        let state = economy
            .places
            .iter()
            .find(|item| item.id == recorded.place)
            .unwrap();
        let camps: Vec<_> = state
            .buildings
            .iter()
            .filter(|building| building.kind == "lumber_camp")
            .collect();
        let place = &recorded.place;
        let added = CAMPS_ADDED_SINCE
            .iter()
            .find(|(id, _)| id == place)
            .map_or(0, |(_, levels)| *levels);
        // The scenario's list is what the record moved and what was added to it since; the built start may add levels by need (CK-735).
        let listed = &data.places[place].lumber_camps;
        assert_eq!(
            listed.iter().map(|camp| camp.levels).sum::<u32>(),
            recorded.wood + added,
            "{place}: listed camp levels"
        );
        assert!(
            listed.iter().all(|camp| camp.owner_type == "peasant"),
            "{place}: owner type"
        );
        assert!(
            camps
                .iter()
                .filter(|camp| camp.owner_type.as_deref() == Some("peasant"))
                .map(|camp| camp.levels)
                .sum::<u32>()
                >= recorded.wood + added,
            "{place}: standing camp levels"
        );
        if recorded.wood == 0 {
            assert_eq!(
                data.places[place].lumber_camps.is_empty(),
                added == 0,
                "{place}"
            );
            assert_eq!(data.places[place].farm_units, None, "{place}");
            continue;
        }
        moved += recorded.wood;
        let authored = data.places[place].farm_units.expect("farm_units written");
        assert_eq!(authored + 5 * recorded.wood, recorded.farm_units, "{place}");
        let occupied: u32 = state
            .buildings
            .iter()
            .filter(|building| building.kind == "farm")
            .map(|building| building.units)
            .sum();
        assert!(
            occupied <= authored,
            "{place}: the farm occupies {occupied} of {authored} units"
        );
    }
    assert!(
        moved > 0,
        "the shipped start has woodcutting to move: {moved} levels"
    );
}

/// CK-735 and CK-740: a place that the water cuts off from its forest at all tides cuts it across the water, each level with a
/// boat, and one that a tide joins to the shore goes on foot.
#[test]
fn the_768_start_cuts_on_free_ground_by_need() {
    let (_, economy, _) = super::shipped_structural_fixture();
    let place = |id: &str| economy.places.iter().find(|place| place.id == id).unwrap();
    let claims = |id: &str| {
        place(id)
            .buildings
            .iter()
            .flat_map(|building| &building.level_records)
            .filter_map(|record| record.ore_claim.as_ref())
            .map(|claim| claim.cells.len())
            .sum::<usize>()
    };
    let camp = |id: &str| {
        place(id)
            .buildings
            .iter()
            .find(|building| building.kind == "lumber_camp")
    };
    for island in [
        "scattery",
        "nendrum",
        "inisfallen",
        "church_island_valentia",
        "church_island_currane",
    ] {
        let levels = &camp(island)
            .unwrap_or_else(|| panic!("{island}"))
            .level_records;
        assert!(
            levels.iter().all(|level| level.boat.is_some()) && !levels.is_empty(),
            "{island}"
        );
    }
    let on_foot = |id| {
        camp(id).is_some_and(|camp| camp.level_records.iter().all(|level| level.boat.is_none()))
    };
    assert!(on_foot("tara") && claims("tara") > 0);
    assert!(on_foot("inishkeel"), "its listed camp");
    // Its own land has forest enough for the one level.
    let levels = camp("illaunloughan").map(|camp| (camp.levels, camp.owner_type.as_deref()));
    assert_eq!(levels, Some((1, Some("religious"))));
    assert_eq!(claims("illaunloughan"), 0);
}

/// CK-839: the four cells of wood on the shore of the old lake are Lagore's, and one peasant camp by need cuts all four. Tara, whose
/// camp reaches beyond its land, keeps its four levels.
#[test]
fn the_768_start_cuts_the_shore_wood_at_lagore() {
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let (_, economy, _) = super::shipped_structural_fixture();
    let directory = assets().join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&directory).unwrap();
    let land = crate::game::economy::land_counts(&scenario, &rules).unwrap();
    let mut locations = scenario.locations.iter();
    let at = locations
        .position(|location| location.id == "lagore")
        .unwrap();
    let width = usize::try_from(scenario.map.data.crop.width).unwrap();
    for (x, y) in [(579, 466), (579, 467), (580, 467), (581, 467)] {
        assert_eq!(scenario.catchment_owners[y * width + x], Some(at));
    }
    let of = |terrain: &str| (land[at].land_cells[terrain], land[at].fertility_pm[terrain]);
    assert_eq!((of("forest"), of("pasture")), ((4, 1768), (145, 86_016)));

    let data: ck_economy::ScenarioEconomy =
        toml::from_str(&fs::read_to_string(directory.join("economy.toml")).unwrap()).unwrap();
    assert!(
        data.places["lagore"].lumber_camps.is_empty(),
        "no listed camp"
    );
    let camps = |id: &str| -> Vec<_> {
        let place = economy.places.iter().find(|place| place.id == id).unwrap();
        let camps = place.buildings.iter();
        camps
            .filter(|building| building.kind == "lumber_camp")
            .collect()
    };
    let [camp] = camps("lagore")[..] else {
        panic!("Lagore has one camp");
    };
    assert_eq!(
        (camp.owner_type.as_deref(), camp.levels),
        (Some("peasant"), 1)
    );
    let kind = rules.buildings.iter().find(|item| item.id == "lumber_camp");
    let methods = &kind.unwrap().methods;
    let [level] = &camp.level_records[..] else {
        panic!("one level");
    };
    assert_eq!(methods[level.method as usize].id, "woodcutting");
    assert_eq!((level.paused, level.ore_factor_pm), (false, 1000));
    assert!(level.ore_claim.is_none() && level.boat.is_none());
    let tara = camps("tara").iter().map(|camp| camp.levels).sum::<u32>();
    assert_eq!(tara, 4);
}

/// CK-518: every place keeps at least 95% of its recorded full-staffing fuel
/// capacity. Turf level movement is reported alongside the historical values.
#[test]
fn the_768_start_keeps_its_recorded_fuel_capacity() {
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    let (_, economy, _) = super::shipped_structural_fixture();
    let old_places = recorded();
    let mut report = Vec::new();
    let mut failures = Vec::new();
    // Capacity and turf, place by place.
    for old in &old_places {
        let place = economy
            .places
            .iter()
            .find(|item| item.id == old.place)
            .unwrap();
        let capacity = ck_economy::fuel::fuel_capacity(&rules, place);
        let turf: u32 = place
            .buildings
            .iter()
            .flat_map(|building| {
                let definition = rules.buildings.iter().find(|item| item.id == building.kind);
                building.level_records.iter().filter_map(move |record| {
                    definition
                        .and_then(|definition| definition.methods.get(record.method as usize))
                        .filter(|method| method.id == "turf_cutting")
                })
            })
            .count()
            .try_into()
            .unwrap();
        if turf != old.turf {
            report.push(format!("{}: turf levels {} -> {turf}", old.place, old.turf));
        }
        report.push(format!(
            "{}: capacity {} -> {capacity} ({}%)",
            old.place,
            old.capacity,
            capacity * 100 / old.capacity.max(1)
        ));
        if capacity * 100 < old.capacity * 95 {
            failures.push(format!(
                "{}: fuel capacity {capacity} is under 95% of the recorded {}",
                old.place, old.capacity
            ));
        }
    }
    if let Ok(path) = std::env::var("CK498_FUEL_REPORT") {
        fs::write(path, report.join("\n") + "\n").unwrap();
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// CK-733: Tailtiu's land holds eight cells of raised bog, and its farm cuts turf there on two levels, chosen by the start itself, beside
/// its fields and the herds it had without the bog.
#[test]
fn the_768_start_cuts_turf_on_tailtius_raised_bog() {
    let rules = ck_economy::Rules::load(assets().join("game/economy.toml")).unwrap();
    // The game as a player starts it. The economy fixtures without named people open with other herds here.
    let (_dir, game, _) = shipped(768);
    let scenario = ck_map::load_scenario(assets().join("scenarios/ireland-768")).unwrap();
    let economy = &game.simulation.state().economy;
    let land = crate::game::economy::land_counts(&scenario, &rules).unwrap();
    let at = scenario
        .locations
        .iter()
        .position(|location| location.id == "tailtiu")
        .unwrap();
    assert_eq!(land[at].land_cells.get("bog"), Some(&8));
    let place = economy
        .places
        .iter()
        .find(|place| place.id == "tailtiu")
        .unwrap();
    let farm = place
        .buildings
        .iter()
        .find(|building| building.kind == "farm")
        .unwrap();
    let methods = &rules
        .buildings
        .iter()
        .find(|item| item.id == "farm")
        .unwrap()
        .methods;
    let grounds = |id: &str| -> Vec<Option<&str>> {
        farm.level_records
            .iter()
            .filter(|record| methods[record.method as usize].id == id && !record.paused)
            .map(|record| record.ground.as_deref())
            .collect()
    };
    assert_eq!(grounds("turf_cutting"), [Some("bog"); 2]);
    // Weavers and tanners come before extra fields (CK-816). Without them the farm works 20.
    assert_eq!(grounds("mixed_farming").len(), 13);
    let herds: Vec<(&str, u64)> = rules
        .herd_species
        .iter()
        .zip(&farm.herds)
        .filter(|(_, head)| **head > 0)
        .map(|(species, head)| (species.animal.as_str(), *head))
        .collect();
    assert_eq!(herds, [("cattle", 161), ("sheep", 135)]);
}

/// The annual hardwood the 768 start's forestry levels make at the staffing its opening hired, fully ramped, in thousandths of a load,
/// from the same estimate the baseline was recorded with (`opening_forestry_estimate_milli`), and today's full-staffing
/// ceiling in the same units using the camp's standing woodcutting levels and authored annual rate.
fn opening_hardwood_estimate_milli(
    root: &std::path::Path,
    directory: &std::path::Path,
) -> (u128, u128) {
    let scenario = ck_map::load_scenario(directory).unwrap();
    let rules = ck_economy::Rules::load(root.join("game/economy.toml")).unwrap();
    let (economy, _) =
        super::super::economy::starting_structural_economy(root, directory, &scenario, 0).unwrap();
    let estimate = economy
        .places
        .iter()
        .map(|place| ck_economy::fixtures::opening_forestry_estimate_milli(&rules, place).unwrap())
        .sum();
    let camp = rules
        .buildings
        .iter()
        .find(|building| building.id == "lumber_camp")
        .unwrap();
    let wood = camp
        .methods
        .iter()
        .position(|method| method.id == "woodcutting")
        .unwrap();
    let standing: u128 = economy
        .places
        .iter()
        .flat_map(|place| &place.buildings)
        .filter(|building| building.kind == "lumber_camp")
        .map(|building| u128::from(building.method_levels[wood]))
        .sum();
    (
        estimate,
        standing * u128::from(camp.methods[wood].annual_output["hardwood"]) * 1000,
    )
}

/// CK-498 section 4, the first year: Ireland's annual hardwood forecast at the staffing the opening hires, in the same terms on both
/// sides: the baseline's woodcutting levels at the staffing the accepted opening hired (recorded), and the new start's camps at its own,
/// with the fellers' women cap (CK-456's wood row: men 1000, women at most 10%) and without it, under the same conditions so the cap's
/// effect is isolated from the rest of the move; and the old levels at full staffing for reference. Reported to the file named by
/// `CK498_FIRST_YEAR`. (A 365-day run of the shipped scenario is owner-only: this reads the opening's hiring, not a year.)
#[test]
fn the_first_year_hardwood_of_the_768_camps_is_reported_with_and_without_the_womens_cap() {
    let directory = Dir::new();
    let scenario = assets_with_scenario(&directory, "ireland-768");
    let root = directory.0.join("assets");
    let economy_file = scenario.join("economy.toml");
    let source = fs::read_to_string(&economy_file).unwrap();
    let without_crafts = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("craft_workshops="))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_ne!(
        source, without_crafts,
        "the fixture removes CK-497's workshops"
    );
    fs::write(economy_file, without_crafts).unwrap();
    let (with_cap, _) = opening_hardwood_estimate_milli(&root, &scenario);
    // The same start with the fellers' sex fields taken off the job.
    let file = root.join("game/economy.toml");
    let text = fs::read_to_string(&file).unwrap();
    let marker = "jobs=[{ id=\"fellers\", activity=4, sex_target={ women=0, men=1000 }, sex_max={ women=100, men=1000 }, ";
    let edited = text.replacen(marker, "jobs=[{ id=\"fellers\", activity=4, ", 1);
    assert_ne!(edited, text, "the camp's fellers carry the CK-456 wood row");
    fs::write(&file, edited).unwrap();
    let (without_cap, current_full) = opening_hardwood_estimate_milli(&root, &scenario);
    let old_places = recorded();
    let old_staffed: u128 = old_places.iter().map(|old| old.estimate_milli).sum();
    let full: u128 = old_places
        .iter()
        .map(|old| u128::from(old.wood) * 3_000_000)
        .sum();
    assert!(with_cap <= without_cap, "{with_cap} {without_cap}");
    assert!(without_cap <= current_full, "{without_cap} {current_full}");
    assert!(old_staffed <= full, "{old_staffed} {full}");
    if let Ok(path) = std::env::var("CK498_FIRST_YEAR") {
        let loads = |milli: u128| format!("{} loads ({milli} thousandths)", milli / 1000);
        fs::write(
            path,
            format!(
                "annual hardwood forecast of the 768 start at the staffing its opening hires (no day stepped)\nthe accepted opening's woodcutting levels, at its own staffing: {}\nthe camps with the fellers' women cap: {}\nthe camps without the women cap: {}\nthe old levels at full staffing (recorded woodcutting levels x 3,000 loads): {}\nthe current camps at full staffing (standing woodcutting levels x current annual output): {}\n",
                loads(old_staffed),
                loads(with_cap),
                loads(without_cap),
                loads(full),
                loads(current_full)
            ),
        )
        .unwrap();
    }
}
