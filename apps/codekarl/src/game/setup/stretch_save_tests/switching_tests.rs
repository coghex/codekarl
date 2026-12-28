//! Level-switching, year-end save/load, switch-stamp validation and shipped-network tests.

use super::*;

#[test]
// Long run: selected by app.long.
fn app_long_a_shipped_game_saved_at_a_move_with_founders_loads_both_ways_and_follows_the_unbroken_game()
 {
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let mut unbroken = engineered_start(&dir.0, (12, 1, 9), None, true);
    // CK-514: started at 09:00 on 1 December with November's decision already made (see `engineered_start`), so the move and its
    // founders come at that noon, under a day from the start. Each farm has an empty herd and a milker ready, so the herding move
    // introduces cattle founders.
    step_to(&mut unbroken, 12, 1, 11);
    let mut checkpoints = vec![load_both_ways(
        &dir.0,
        &game,
        &unbroken,
        "11:00 on 1 December",
        shipped_start_on_december_morning,
    )];
    for _ in 0..2 {
        crate::testing::assert_step_succeeds(&mut unbroken.simulation);
    }
    let methods_now = level_methods(&unbroken);
    assert_ne!(
        methods_now,
        level_methods(&checkpoints[0].started),
        "a level moved at that noon"
    );
    let founders = founder_buildings(&checkpoints[0].started, &unbroken);
    assert!(
        !founders.is_empty(),
        "founders arrived in a level that moved"
    );
    checkpoints.push(load_both_ways(
        &dir.0,
        &game,
        &unbroken,
        "13:00 on 1 December",
        shipped_start_on_december_morning,
    ));
    // Both loads preserve the new method, founders, paydays and switch stamp.
    for loaded in &checkpoints[1..] {
        for (place, index) in &founders {
            let want = unbroken
                .simulation
                .state()
                .economy
                .places
                .iter()
                .find(|p| &p.id == place)
                .unwrap();
            let original_method = checkpoints[0]
                .started
                .simulation
                .state()
                .economy
                .places
                .iter()
                .find(|p| &p.id == place)
                .unwrap()
                .buildings[*index]
                .level_records[0]
                .method;
            for state in [loaded.started.simulation.state(), loaded.playing.state()] {
                let got = state
                    .economy
                    .places
                    .iter()
                    .find(|p| &p.id == place)
                    .unwrap();
                assert_eq!(got.buildings[*index], want.buildings[*index], "{place}");
                assert!(got.buildings[*index].herds.iter().any(|h| *h > 0));
                assert!(
                    got.buildings[*index].level_records.iter().any(|r| {
                        r.method != original_method && r.last_switch == Some((768, 12))
                    })
                );
            }
        }
    }
    // Every loaded game, kept and stepped from its checkpoint through 16:00 that day, makes the unbroken game's moves. (The year end,
    // once the second half of this test, is the test below.)
    step_to(&mut unbroken, 12, 1, 16);
    let end = unbroken.simulation.date().unwrap();
    for loaded in &mut checkpoints {
        follow_to(loaded, &unbroken, end);
    }
}

/// CK-514: the turn of the year through both load paths, on a shipped game started at 22:00 on 31 December (under a day: 18 steps). The
/// game keeps a level whose switch stamp is from 768; it is saved on the 31st, and at 11:00 and 13:00 on 1 January (the January payday
/// and the monthly look), and each save is loaded by a start from it and by a load during play, then followed three hours past the
/// payday noon. This is the year-end half of the founders test that CK-514 first dropped.
#[test]
// Long run: selected by app.long.
fn app_long_a_shipped_game_saved_across_the_year_end_loads_both_ways_and_follows_the_unbroken_game()
{
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let mut unbroken = engineered_start(&dir.0, (12, 31, 22), Some((768, 12)), false);
    assert!(
        level_methods(&unbroken)
            .iter()
            .any(|level| level.4.is_some_and(|(year, _)| year == 768)),
        "a level holds a switch stamp from 768"
    );
    let mut checkpoints = vec![load_both_ways(
        &dir.0,
        &game,
        &unbroken,
        "22:00 on 31 December",
        shipped_start_on_new_years_eve,
    )];
    step_to(&mut unbroken, 1, 1, 11);
    checkpoints.push(load_both_ways(
        &dir.0,
        &game,
        &unbroken,
        "11:00 on 1 January",
        shipped_start_on_new_years_eve,
    ));
    for _ in 0..2 {
        crate::testing::assert_step_succeeds(&mut unbroken.simulation);
    }
    checkpoints.push(load_both_ways(
        &dir.0,
        &game,
        &unbroken,
        "13:00 on 1 January",
        shipped_start_on_new_years_eve,
    ));
    step_to(&mut unbroken, 1, 1, 16);
    let end = unbroken.simulation.date().unwrap();
    for loaded in &mut checkpoints {
        follow_to(loaded, &unbroken, end);
    }
}

/// Each stamp is refused on both load paths (CK-514: one new game and one running game serve every stamp, since each start is the slow
/// part): a start from a save carrying it names the building and the level, and a load during play refuses it and leaves the running
/// game, its storage and its readers as they were.
fn reject_switch_stamps_on_both_load_paths(stamps: &[(u16, u8)]) {
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let new_game = || shipped_start(&dir.0, None);
    let source = new_game();
    let path = crate::game::saves::quicksave_path(&game.saves);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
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
    for &stamp in stamps {
        let mut save = source.simulation.save(source.identity.meta(42));
        let farm = target(&mut save);
        farm.level_records[0].last_switch = Some(stamp);
        let mut archive_file = fs::File::open(source.storage.path.join("ARCH")).unwrap();
        let mut logs_file = fs::File::open(source.storage.path.join("LOGS")).unwrap();
        let lengths = (
            archive_file.metadata().unwrap().len(),
            logs_file.metadata().unwrap().len(),
        );
        let mut file = fs::File::create(&path).unwrap();
        save.write_with_sections(
            &mut file,
            &mut [
                (*b"ARCH", lengths.0, &mut archive_file),
                (*b"LOGS", lengths.1, &mut logs_file),
            ],
        )
        .unwrap();
        // A start from the save names the building and the level.
        let message = prepare(
            &Request {
                game: &game,
                vms: &[],
                load: Some(&path),
                seed: None,
            },
            || Ok(42),
            &mut |_, _| {},
        )
        .err()
        .expect("a start from the save refuses it");
        assert!(
            message.contains("building farm")
                && message.contains("level 0")
                && message.contains(&stamp.0.to_string()),
            "{message}"
        );
        // A load during play refuses it too, and the running game, its storage and its readers are as they were.
        let before = core.digest();
        records.lock().unwrap().clear();
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert!(
            records
                .lock()
                .unwrap()
                .iter()
                .any(|line| line.contains("building farm") && line.contains("level 0")),
            "{stamp:?}: {:?}",
            records.lock().unwrap()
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
}

#[test]
fn both_load_paths_accept_current_and_previous_december_switch_stamps() {
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let source = shipped_start(&dir.0, None);
    let running = shipped_start(&dir.0, None);
    let mut core = test_core(
        running,
        game.saves.clone(),
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        },
    );
    // Each stamp is loaded from a save made from the same unmodified world.
    for (date, stamp) in [
        (
            Date {
                year: 768,
                month: 10,
                day: 9,
                hour: 0,
            },
            (768, 10),
        ),
        (
            Date {
                year: 769,
                month: 1,
                day: 1,
                hour: 0,
            },
            (768, 12),
        ),
    ] {
        let mut save = source.simulation.save(source.identity.meta(42));
        save.time = GameTime::from_date(date).unwrap();
        // Switch-stamp fixtures construct an otherwise fresh world at the test clock.
        save.state.economy.supper = ck_economy::SupperState::default();
        ck_economy::initialize_supper(
            source.economy_rules.as_deref().unwrap(),
            &mut save.state.economy,
            save.time.hours(),
        )
        .unwrap();
        target(&mut save).level_records[0].last_switch = Some(stamp);
        let path = crate::game::saves::quicksave_path(&game.saves);
        write_save(&source, &save, &path);
        let started = shipped_start(&dir.0, Some(&path));
        assert!(
            level_methods(&started)
                .iter()
                .any(|level| level.4 == Some(stamp))
        );
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert!(
            core.state()
                .economy
                .places
                .iter()
                .flat_map(|p| &p.buildings)
                .flat_map(|b| &b.level_records)
                .any(|record| record.last_switch == Some(stamp))
        );
    }
}

#[test]
fn both_load_paths_refuse_invalid_and_future_switch_months() {
    reject_switch_stamps_on_both_load_paths(&[(768, 12), (768, 0), (768, 13), (769, 1)]);
}

#[test]
#[ignore = "the full shipped-year witness runs only in the methods.year group, and only when the owner asks for it"]
fn shipped_yearly_monthly_looks_report_passing_moves() {
    let dir = crate::testing::Dir::new();
    let mut game = shipped_start(&dir.0, None);
    let land = game.view_wiring().land_by_place;
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    for _ in 0..12 {
        while {
            let date = game.simulation.date().unwrap();
            date.day != 1 || date.hour != 11
        } {
            game.simulation.step().unwrap();
        }
        let prices: Vec<_> = game
            .simulation
            .state()
            .economy
            .places
            .iter()
            .map(|p| p.prices_milli.clone())
            .collect();
        game.simulation.step().unwrap();
        game.simulation.step().unwrap();
        let date = game.simulation.date().unwrap();
        let mut passing = BTreeMap::<(String, String), usize>::new();
        for (place_index, place) in game.simulation.state().economy.places.iter().enumerate() {
            for (index, building) in place.buildings.iter().enumerate() {
                let def = rules
                    .buildings
                    .iter()
                    .find(|d| d.id == building.kind)
                    .unwrap();
                if def.methods.len() < 2 {
                    continue;
                }
                let result = ck_economy::switching::look(
                    &rules,
                    place,
                    &land[&place.id],
                    index,
                    date.month,
                    &prices[place_index],
                    &BTreeMap::new(),
                )
                .unwrap();
                for item in result.moves.iter().filter(|item| {
                    !item.surplus.negative
                        && item.surplus.magnitude.numerator != ck_economy::bigint::Big::default()
                }) {
                    let record = building
                        .level_records
                        .iter()
                        .find(|r| r.number == item.level)
                        .unwrap();
                    *passing
                        .entry((
                            def.methods[record.method as usize].id.clone(),
                            def.methods[item.method].id.clone(),
                        ))
                        .or_default() += 1;
                }
            }
        }
        println!("{}-{:02}: {passing:?}", date.year, date.month);
        while game.simulation.date().unwrap().day == 1 {
            game.simulation.step().unwrap();
        }
    }
}

#[test]
fn shipped_network_initializes_every_stretch_and_exactly_the_five_roads() {
    let prepared = shipped_opening();
    let network = prepared.scenario.network.as_ref().unwrap();
    let states = &prepared.state.stretches;
    assert_eq!(states.len(), network.stretches.len());
    let crossing_stretches: Vec<_> = network
        .stretches
        .iter()
        .filter(|s| s.crossings.is_some())
        .collect();
    assert_eq!(crossing_stretches.len(), 45);
    assert_eq!(
        crossing_stretches.iter().filter(|s| s.is_land()).count(),
        43
    );
    assert_eq!(
        crossing_stretches
            .iter()
            .map(|s| s.crossings.as_ref().unwrap().len())
            .sum::<usize>(),
        47
    );
    let roads: std::collections::BTreeSet<_> = network
        .roads
        .iter()
        .flat_map(|road| &road.links)
        .flat_map(|id| {
            network
                .links
                .iter()
                .find(|link| &link.id == id)
                .unwrap()
                .stretches
                .iter()
                .map(|(id, _)| *id)
        })
        .collect();
    assert_eq!(network.roads.len(), 5);
    for stretch in &network.stretches {
        let state = &states[&stretch.id];
        assert_eq!(
            state.category,
            u8::from(stretch.category == ck_map::LandCategory::Road)
        );
        assert_eq!(state.level, stretch.level);
        assert_eq!(state.condition, 1000);
        assert_eq!(state.category == 1, roads.contains(&stretch.id));
        if roads.contains(&stretch.id) {
            assert_eq!(state.level, 1);
        }
    }
}
