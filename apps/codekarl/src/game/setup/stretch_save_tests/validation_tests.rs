//! Save validation and refusal tests for stretches, fuel, levels, travel, trade and weather lists.

use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The same malformed saves must be checked through both loaders and their storage bindings."
)]
fn both_load_paths_refuse_bad_stretch_states_before_installing_storage() {
    let dir = crate::testing::Dir::new();
    let (game, prepared) = fixture(&dir.0);
    let original = prepared.simulation.state().stretches.clone();
    let ids: Vec<_> = original.keys().copied().collect();
    let mut cases = Vec::new();
    let mut missing = original.clone();
    missing.remove(&ids[0]);
    cases.push((missing, format!("missing stretch {}", ids[0])));
    let mut extra = original.clone();
    extra.insert(u64::MAX, original[&ids[0]].clone());
    cases.push((extra, format!("unexpected stretch {}", u64::MAX)));
    let mut both = original.clone();
    both.remove(&ids[0]);
    both.remove(&ids[1]);
    both.insert(u64::MAX, original[&ids[0]].clone());
    cases.push((both, format!("missing stretch {}", ids[0])));
    for (field, value) in [("category", 2), ("level", 6), ("condition", 1001)] {
        let mut bad = original.clone();
        let s = bad.get_mut(&ids[0]).unwrap();
        match field {
            "category" => s.category = u8::try_from(value).unwrap(),
            "level" => s.level = u8::try_from(value).unwrap(),
            _ => s.condition = value,
        }
        cases.push((bad, format!("stretch {}: invalid {field} {value}", ids[0])));
    }
    let path = crate::game::saves::quicksave_path(&game.saves);
    let handle = Arc::clone(prepared.storage.handle.as_ref().unwrap());
    let archive = Arc::clone(prepared.storage.cell.as_ref().unwrap());
    let logs = Arc::clone(prepared.storage.log_cell.as_ref().unwrap());
    let original_path = handle.lock().unwrap().clone();
    let original_archive = archive.lock().unwrap().clone().unwrap();
    let original_logs = logs.lock().unwrap().clone().unwrap();
    for (bad, error) in cases {
        save_with(&prepared, &path, bad);
        let startup = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        assert!(startup.err().unwrap().contains(&error));
        let records = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&records);
        // Use a fresh prepared game for each refusal, with the actual attached storage and readers.
        let (_, running) = fixture(&dir.0);
        let (_, unbroken) = fixture(&dir.0);
        let running_handle = Arc::clone(running.storage.handle.as_ref().unwrap());
        let running_archive = Arc::clone(running.storage.cell.as_ref().unwrap());
        let running_logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
        let before_path = running_handle.lock().unwrap().clone();
        let before_archive = running_archive.lock().unwrap().clone().unwrap();
        let before_logs = running_logs.lock().unwrap().clone().unwrap();
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        let mut control = test_core(
            unbroken,
            game.saves.clone(),
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        let before = core.digest();
        assert_eq!(before, control.digest());
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert!(
            records
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains(&error))
        );
        assert_eq!(core.digest(), before);
        for world in [&mut core, &mut control] {
            world.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
            for second in 1..=13 {
                world.run_wake(Duration::from_secs(second), &mut || None);
            }
        }
        assert_eq!(core.digest(), control.digest());
        assert_eq!(core.snapshot().date.hour, 13, "the noon tick has completed");
        assert_eq!(*running_handle.lock().unwrap(), before_path);
        assert!(Arc::ptr_eq(
            running_archive.lock().unwrap().as_ref().unwrap(),
            &before_archive
        ));
        assert!(Arc::ptr_eq(
            running_logs.lock().unwrap().as_ref().unwrap(),
            &before_logs
        ));
    }
    assert_eq!(*handle.lock().unwrap(), original_path);
    assert!(Arc::ptr_eq(
        archive.lock().unwrap().as_ref().unwrap(),
        &original_archive
    ));
    assert!(Arc::ptr_eq(
        logs.lock().unwrap().as_ref().unwrap(),
        &original_logs
    ));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each invalid fuel field is checked through both real load paths and their storage readers."
)]
fn both_load_paths_refuse_invalid_fuel_and_older_builds_without_installing_storage() {
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let new_game = || {
        prepare(
            &Request {
                game: &game,
                vms: &[],
                load: None,
                seed: Some(42),
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap()
    };
    crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0));
    let source = new_game();
    let path = crate::game::saves::quicksave_path(&game.saves);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    for (case, expected) in [
        (0, "hearth"),
        (1, "burned"),
        (2, "death_carry"),
        (3, "save is from build"),
    ] {
        let mut save = source.simulation.save(source.identity.meta(42));
        let pop = save
            .state
            .economy
            .places
            .iter_mut()
            .flat_map(|place| &mut place.pops)
            .next()
            .unwrap();
        match case {
            0 => pop.consumption.hearth_milli = 1000,
            1 => {
                pop.consumption.fuel_need_month = 1;
                pop.consumption.fuel_burned_month = 2;
            }
            2 => pop.consumption.fuel_death_carry = 12_000_000,
            _ => save.meta.build = format!("{}+0000000000000000", env!("CARGO_PKG_VERSION")),
        }
        let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
        let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
        let lengths = (
            archive.metadata().unwrap().len(),
            logs.metadata().unwrap().len(),
        );
        let mut file = fs::File::create(&path).unwrap();
        save.write_with_sections(
            &mut file,
            &mut [
                (*b"ARCH", lengths.0, &mut archive),
                (*b"LOGS", lengths.1, &mut logs),
            ],
        )
        .unwrap();
        let result = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        assert!(result.err().unwrap().contains(expected));
        let running = new_game();
        let handle = Arc::clone(running.storage.handle.as_ref().unwrap());
        let archive = Arc::clone(running.storage.cell.as_ref().unwrap());
        let logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
        let before_path = handle.lock().unwrap().clone();
        let before_archive = archive.lock().unwrap().clone().unwrap();
        let before_logs = logs.lock().unwrap().clone().unwrap();
        let records = Arc::new(Mutex::new(Vec::new()));
        let output = Arc::clone(&records);
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| output.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        let before = core.digest();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert!(
            records
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains(expected))
        );
        assert_eq!(core.digest(), before);
        assert_eq!(*handle.lock().unwrap(), before_path);
        assert!(Arc::ptr_eq(
            archive.lock().unwrap().as_ref().unwrap(),
            &before_archive
        ));
        assert!(Arc::ptr_eq(
            logs.lock().unwrap().as_ref().unwrap(),
            &before_logs
        ));
    }
}

/// The first farm with two or more levels: the building each level-record case changes.
pub(super) fn target(save: &mut Save<GameState>) -> &mut ck_economy::BuildingState {
    save.state
        .economy
        .places
        .iter_mut()
        .flat_map(|place| &mut place.buildings)
        .find(|building| building.kind == "farm" && building.level_records.len() >= 2)
        .expect("the start has a farm of two levels")
}

/// The first such farm with a field at a place that cuts no wood and no turf on its own land, only on free ground beyond it if at all: a
/// save whose levels' own cells exceed the place's forest or bog is refused where some are cut (CK-734). Since CK-839 every farming place
/// cuts wood or turf.
fn uncut_target(save: &mut Save<GameState>) -> &mut ck_economy::BuildingState {
    const TURF: usize = 2;
    save.state
        .economy
        .places
        .iter_mut()
        .filter(|place| {
            place.buildings.iter().all(|building| {
                building.level_records.iter().all(|record| {
                    let cuts = building.kind == "lumber_camp"
                        || (building.kind == "farm" && record.method as usize == TURF);
                    let beyond = record.ore_claim.as_ref();
                    !cuts || beyond.is_some_and(|claim| claim.local_pm == 0)
                })
            })
        })
        .flat_map(|place| &mut place.buildings)
        .find(|building| {
            building.kind == "farm"
                && building.level_records.len() >= 2
                && building.method_levels[0] > 0
        })
        .expect("the start has a farm of two levels with a field where no own ground is cut")
}

/// A field level's ground changed, as a played game's field on forest or bog ground would have it.
fn field_on(building: &mut ck_economy::BuildingState, ground: &str) {
    let at = building
        .level_records
        .iter()
        .position(|record| record.method == 0)
        .expect("the farm has a field level");
    building.level_records[at].ground = Some(ground.to_owned());
}

/// A farm whose every level was cut at the start: no levels, no records, no counts.
fn cut_farm(building: &mut ck_economy::BuildingState) {
    building.levels = 0;
    building.level_records.clear();
    building.method_levels.fill(0);
}

/// A cut farm has no job places; clear both mirrors just as a switch would.
fn clear_cut_employment(save: &mut Save<GameState>) {
    for place in &mut save.state.economy.places {
        for (index, building) in place.buildings.iter_mut().enumerate() {
            if building.kind == "farm" && building.levels == 0 {
                building.employment.fill(ck_economy::Employment::default());
                for pop in &mut place.pops {
                    pop.employment[index] = ck_economy::Employment::default();
                }
            }
        }
    }
}

/// The sums of a building follow its records, as a played game's do.
pub(super) fn fix_sums(rules: &Rules, building: &mut ck_economy::BuildingState) {
    let definition = rules
        .buildings
        .iter()
        .find(|item| item.id == building.kind)
        .unwrap();
    (building.method_suitability, building.herd_grazing_sums) =
        ck_economy::derive_level_sums(rules, definition, &building.level_records).unwrap();
}

/// A running game's quickload of the save written last installs it, with no refusal logged.
fn assert_quickload_installs(
    core: &mut Core<GameState, GameCommand>,
    records: &Mutex<Vec<String>>,
    label: &str,
    expected: &ck_economy::EconomyState,
) {
    records.lock().unwrap().clear();
    let before = core.digest();
    core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let lines = records.lock().unwrap();
    assert!(
        !lines.iter().any(|line| line.contains("refused")),
        "{label}: {lines:?}"
    );
    assert_ne!(core.digest(), before, "{label}: the save is installed");
    assert_eq!(
        &core.state().economy,
        expected,
        "{label}: exactly the saved economy"
    );
}

type LevelChange = fn(&mut ck_economy::BuildingState);

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Each invalid level record is checked through both real load paths and their storage readers."
)]
fn both_load_paths_refuse_invalid_level_records_and_accept_land_levels_on_forest_and_bog() {
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let new_game = || {
        prepare(
            &Request {
                game: &game,
                vms: &[],
                load: None,
                seed: Some(42),
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .unwrap()
    };
    crate::testing::seed_shared_prepared(&game, (768, 10, 9, 0));
    let source = new_game();
    let path = crate::game::saves::quicksave_path(&game.saves);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // The first farm with two or more levels is the building each case changes.
    let write = |save: &Save<GameState>| {
        let mut archive = fs::File::open(source.storage.path.join("ARCH")).unwrap();
        let mut logs = fs::File::open(source.storage.path.join("LOGS")).unwrap();
        let lengths = (
            archive.metadata().unwrap().len(),
            logs.metadata().unwrap().len(),
        );
        let mut file = fs::File::create(&path).unwrap();
        save.write_with_sections(
            &mut file,
            &mut [
                (*b"ARCH", lengths.0, &mut archive),
                (*b"LOGS", lengths.1, &mut logs),
            ],
        )
        .unwrap();
    };
    let start_from = || {
        prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
    };
    // Each fault of rule 12 in turn: method, ground, paydays, numbers, counts and carries.
    // Farm woodcutting moved to the lumber camp in CK-498.
    let refusals: [(&str, LevelChange); 15] = [
        ("is not one of the building's", |b| {
            b.level_records[0].method = 99;
        }),
        ("does not fit", |b| b.level_records[0].ground = None),
        ("does not fit", |b| {
            // A field level on ground that is no land terrain.
            b.level_records[0].ground = Some("sea".to_owned());
        }),
        ("does not fit", |b| {
            // A turf level on pasture ground.
            b.level_records[0].method = 2;
            b.level_records[0].ground = Some("pasture".to_owned());
        }),
        ("does not fit", |b| {
            // A turf level on forest ground.
            b.level_records[0].method = 2;
            b.level_records[0].ground = Some("forest".to_owned());
        }),
        ("does not fit", |b| {
            // A sea level with ground.
            b.level_records[0].method = 1;
            b.level_records[0].ground = Some("pasture".to_owned());
        }),
        ("missing unpaid work account", |b| {
            let record = b
                .level_records
                .iter_mut()
                .find(|record| record.method == 0)
                .unwrap();
            let good = record.unpaid_work.keys().next().unwrap().clone();
            record.unpaid_work.remove(&good);
        }),
        ("unexpected unpaid work account", |b| {
            b.level_records[0]
                .unpaid_work
                .insert("not_a_product".into(), ck_economy::bigint::Big::default());
        }),
        ("completed paydays", |b| b.level_records[0].paydays = 14),
        ("the number is used twice", |b| {
            b.level_records[0].number = b.level_records[1].number;
        }),
        ("the number is not below", |b| {
            b.level_records[0].number = b.levels;
        }),
        ("the level records count", |b| b.method_levels[0] += 1),
        ("the level records count", |b| {
            b.level_records.pop();
        }),
        ("the saved suitability sums are not those", |b| {
            // The values in order are the derived ones, but one has moved from a method's row to the next one's.
            let moved = b.method_suitability[0].pop().unwrap();
            b.method_suitability[1].insert(0, moved);
        }),
        ("is invalid for fixed tick", |b| {
            b.production_carries[0][0] = ck_economy::daily_production::TICKS_PER_UNIT;
        }),
    ];
    // CK-514: one running game serves every refusal (a new game is the slow part), and every refusal leaves it as it was.
    let running = new_game();
    let handle = Arc::clone(running.storage.handle.as_ref().unwrap());
    let archive = Arc::clone(running.storage.cell.as_ref().unwrap());
    let logs = Arc::clone(running.storage.log_cell.as_ref().unwrap());
    let before_path = handle.lock().unwrap().clone();
    let before_archive = archive.lock().unwrap().clone().unwrap();
    let before_logs = logs.lock().unwrap().clone().unwrap();
    let records = Arc::new(Mutex::new(Vec::new()));
    let output = Arc::clone(&records);
    let mut core = test_core(
        running,
        game.saves.clone(),
        Outputs {
            log: Box::new(move |_, line| output.lock().unwrap().push(line)),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        },
    );
    for (expected, change) in refusals {
        let mut save = source.simulation.save(source.identity.meta(42));
        change(target(&mut save));
        clear_cut_employment(&mut save);
        write(&save);
        let result = start_from();
        let message = result.err().expect("a start from the save refuses it");
        assert!(message.contains(expected), "{message}");
        assert!(message.contains("building farm"), "{message}");
        records.lock().unwrap().clear();
        let before = core.digest();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert!(
            records
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains(expected)),
            "{expected}"
        );
        assert_eq!(core.digest(), before, "the running game is as it was");
        assert_eq!(*handle.lock().unwrap(), before_path);
        assert!(Arc::ptr_eq(
            archive.lock().unwrap().as_ref().unwrap(),
            &before_archive
        ));
        assert!(Arc::ptr_eq(
            logs.lock().unwrap().as_ref().unwrap(),
            &before_logs
        ));
    }
    // Saves that are good records, loaded by both ways: a field level on forest ground and one on bog ground (when the sums follow
    // them as a played game's do), and a farm whose every level was cut with its carries zero, left out, or retained in fixed ticks.
    let good: Vec<(&str, LevelChange)> = vec![
        ("forest ground", |b| field_on(b, "forest")),
        ("bog ground", |b| field_on(b, "bog")),
        ("a farm with every level cut, carries as nothing", |b| {
            cut_farm(b);
            b.production_carries.iter_mut().for_each(|row| row.fill(0));
        }),
        ("a farm with every level cut, carries left out", |b| {
            cut_farm(b);
            b.production_carries.clear();
        }),
        ("a farm with every level cut, a carry retained", |b| {
            cut_farm(b);
            b.production_carries[0][0] = 1;
        }),
    ];
    for (label, change) in good {
        let mut save = source.simulation.save(source.identity.meta(42));
        let farm = uncut_target(&mut save);
        change(farm);
        fix_sums(&rules, farm);
        clear_cut_employment(&mut save);
        write(&save);
        let loaded = start_from().unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(
            loaded.simulation.state().economy,
            save.state.economy,
            "{label}"
        );
        assert_quickload_installs(&mut core, &records, label, &save.state.economy);
    }
    // Daily work can cross the old 32-bit boundary, and a large saved account
    // remains valid through a daily step and both load paths.
    let mut boundary = ck_economy::bigint::Big::new(u128::from(u32::MAX));
    let mut basis = ck_economy::daily_rounding::MonthlyRound::default();
    ck_economy::daily_production::accrue_unpaid_daily(&mut boundary, &mut basis, &[1], 1, false)
        .unwrap();
    assert_eq!(boundary.to_u128(), Some(u128::from(u32::MAX) + 1));
    let mut large = source.simulation.save(source.identity.meta(42));
    let farm = target(&mut large);
    let record = farm
        .level_records
        .iter_mut()
        .find(|record| record.method == 0)
        .unwrap();
    let level_number = record.number;
    record.unpaid_work.insert(
        "oats".into(),
        ck_economy::bigint::Big::new(u128::from(u32::MAX)),
    );
    write(&large);
    let loaded = start_from().expect("a large unpaid account loads");
    assert_eq!(loaded.simulation.state().economy, large.state.economy);
    assert_quickload_installs(
        &mut core,
        &records,
        "a large unpaid account",
        &large.state.economy,
    );
    let daily = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    ck_economy::run_noon_economy(&rules, &mut large.state.economy, daily).unwrap();
    for hour in 12..=18 {
        let date = Date { hour, ..daily };
        if hour == 18 {
            ck_economy::run_supper(&rules, &mut large.state.economy, date, &BTreeMap::new())
                .unwrap();
        }
        ck_economy::run_trade_hour(&rules, &mut large.state.economy, date).unwrap();
    }
    // Save the actual post-supper boundary on the same calendar day.
    large.time = GameTime::from_date(Date { hour: 19, ..daily }).unwrap();
    let updated = target(&mut large)
        .level_records
        .iter()
        .find(|r| r.number == level_number)
        .unwrap()
        .unpaid_work["oats"]
        .to_u128()
        .unwrap();
    assert!(
        updated >= u128::from(u32::MAX),
        "the large account survives the daily step"
    );
    // Daily price-step orders are derived display state and are not saved.
    for place in &mut large.state.economy.places {
        place.last_market_orders = None;
    }
    write(&large);
    let loaded = start_from().expect("the updated account loads again");
    assert_eq!(loaded.simulation.state().economy, large.state.economy);
    assert_quickload_installs(
        &mut core,
        &records,
        "the updated unpaid account",
        &large.state.economy,
    );
    // The largest valid fixed-tick carry loads intact through both paths.
    let mut save = source.simulation.save(source.identity.meta(42));
    target(&mut save).production_carries[0][0] = ck_economy::daily_production::TICKS_PER_UNIT - 1;
    write(&save);
    let loaded = start_from().expect("a carry just below the fixed tick bound loads");
    assert_eq!(loaded.simulation.state().economy, save.state.economy);
    assert_quickload_installs(
        &mut core,
        &records,
        "fixed-tick boundary",
        &save.state.economy,
    );
}

/// CK-433 (11c.8 rule 25): a save written under other travel rules is refused by the same build, though nothing but `game/travel.toml`
/// differs: the rules hash it carries is the hash of the rules it was played under, and the travel rules are in it.
#[test]
fn a_same_build_save_under_other_travel_rules_is_refused_at_start() {
    let dir = crate::testing::Dir::new();
    let source = shipped_start(&dir.0, None);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    // The rules files the hash covers, with the travel rules edited.
    let other = dir.0.join("other-assets");
    fs::create_dir_all(other.join("map/ireland")).unwrap();
    copy_tree(&assets.join("game"), &other.join("game"));
    fs::copy(
        assets.join("map/ireland/terrain.toml"),
        other.join("map/ireland/terrain.toml"),
    )
    .unwrap();
    let travel = fs::read_to_string(other.join("game/travel.toml")).unwrap();
    fs::write(
        other.join("game/travel.toml"),
        format!("{travel}\n# slower\n"),
    )
    .unwrap();
    let mut meta = source.identity.meta(42);
    assert_eq!(
        hashes::rules_hash(&assets).unwrap(),
        meta.rules_hash,
        "the save's own rules are the shipped ones"
    );
    meta.rules_hash = hashes::rules_hash(&other).unwrap();
    assert_ne!(meta.rules_hash, source.identity.rules_hash);
    let save = source.simulation.save(meta);
    let path = crate::game::saves::quicksave_path(&dir.0.join("saves"));
    write_save(&source, &save, &path);
    let game = GameConfig {
        scenario: assets.join("scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let refused = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: Some(&path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    );
    let message = refused.err().expect("the save is refused");
    assert!(message.contains("rules"), "{message}");
}

/// CK-431: a same-build save is read by the same code, and trade state that names a vehicle kind the rules do not have is refused when
/// the game starts from it, before it is installed.
#[test]
fn a_same_build_save_with_malformed_trade_state_is_refused_at_start() {
    let dir = crate::testing::Dir::new();
    let source = shipped_start(&dir.0, None);
    let mut save = source.simulation.save(source.identity.meta(42));
    let goods = save.state.economy.places[0].pops[0].stock.len();
    save.state.economy.trade.jobs = 1;
    save.state.economy.places[0]
        .trade
        .jobs
        .push(ck_economy::Job {
            number: 1,
            pop: 0,
            kind: ck_economy::JobKind::Build {
                vehicle: 99,
                trip: None,
                parts: Vec::new(),
            },
            made: 0,
            need_goods: vec![0; goods],
            need_animals: Vec::new(),
            stock: vec![0; goods],
            animals: Vec::new(),
            fleece: BTreeMap::default(),
            conditions: ck_economy::herd_condition::Conditions::default(),
            hands: None,
            given_up: None,
        });
    let path = crate::game::saves::quicksave_path(&dir.0.join("saves"));
    write_save(&source, &save, &path);
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let refused = prepare(
        &Request {
            game: &game,
            vms: &[],
            load: Some(&path),
            seed: None,
        },
        || Ok(42),
        &mut |_, _| {},
    );
    let message = refused.err().expect("the save is refused").clone();
    assert!(message.contains("trade"), "{message}");
}

#[test]
fn a_root_without_backdrop_refuses_a_nonempty_weather_list() {
    let dir = crate::testing::Dir::new();
    let (game, source) = fixture(&dir.0);
    let path = crate::game::saves::quicksave_path(&game.saves);
    let low = crate::game::lows::Low {
        number: 1,
        x: 21_361_500,
        y: 15_777_500,
        radius: 500_000,
        depth: 3000,
        strongest: 4489,
    };
    let high = crate::game::lows::High {
        number: 1,
        x: 21_228_500,
        y: 15_559_500,
        radius: 800_000,
        height: 2000,
        air: 5000,
        greatest: 2000,
        worn: 0,
        fed: 0,
    };
    for (entries, highs) in [(vec![low], vec![]), (vec![], vec![high])] {
        let mut save = source.simulation.save(source.identity.meta(42));
        save.state.lows = crate::game::lows::Lows {
            next: 2,
            entries,
            highs,
        };
        write_save(&source, &save, &path);
        let result = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        assert!(result.err().unwrap().contains("weather list"));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&lines);
        let (_, running) = fixture(&dir.0);
        let mut core = test_core(
            running,
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| captured.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        let before = core.digest();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(core.digest(), before);
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("weather list"))
        );
    }
}

#[test]
fn malformed_weather_lists_are_refused_by_both_load_paths() {
    let dir = crate::testing::Dir::new();
    let source = shipped_start(&dir.0, None);
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let weather = source.weather.as_ref().unwrap();
    let field =
        crate::game::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
            .unwrap();
    let mut valid = crate::game::lows::Lows::default();
    field
        .place(&mut valid, 21361, 15777, 500_000, 3000)
        .unwrap();
    field
        .place(&mut valid, 21892, 15336, 800_000, 2000)
        .unwrap();
    let mut cases = Vec::new();
    let mut order = valid.clone();
    order.entries.reverse();
    cases.push(order);
    let mut number = valid.clone();
    number.next = 2;
    cases.push(number);
    let mut radius = valid.clone();
    radius.entries[0].radius = 49_999;
    cases.push(radius);
    let mut shared = valid.clone();
    field
        .place_high(&mut shared, [21228, 15559], 800_000, 2000, 5000)
        .unwrap();
    shared.highs[0].number = 2;
    cases.push(shared);
    let mut centre = valid;
    centre.entries[0].y = 0;
    cases.push(centre);
    let path = crate::game::saves::quicksave_path(&game.saves);
    for bad in cases {
        let mut save = source.simulation.save(source.identity.meta(42));
        save.state.lows = bad;
        write_save(&source, &save, &path);
        let result = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        );
        assert!(result.err().unwrap().contains("weather list"));
        let lines = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&lines);
        let mut core = test_core_running(
            shipped_start(&dir.0, None),
            game.saves.clone(),
            Outputs {
                log: Box::new(move |_, line| captured.lock().unwrap().push(line)),
                publish: Box::new(|_| {}),
                fail: Box::new(|e| panic!("{e}")),
            },
        );
        let before = core.digest();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(core.digest(), before);
        assert!(
            lines
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("weather list"))
        );
    }
}
