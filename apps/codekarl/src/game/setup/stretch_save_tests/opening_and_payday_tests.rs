//! Authored-island, opening, payday, stock-segment and storage-cache reload tests.

use super::*;

/// Replay the authored start with the real characters and weather in the islands and their observed recruitment sources.
#[test]
#[ignore = "year-scale: steps ten shipped years; it runs only in the methods.year group, and only when the owner asks for it"]
#[expect(
    clippy::too_many_lines,
    reason = "The fixture keeps its real game setup, the reduced scheduler and all monthly observations together."
)]
fn ten_year_authored_islands_record_death_causes() {
    use std::collections::BTreeSet;
    let dir = crate::testing::Dir::new();
    let prepared = shipped_start(&dir.0, None);
    let included: BTreeSet<String> = [
        "skellig_michael",
        "inishmurray",
        "locha_lein",
        "devenish",
        "ardfert",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let map = &prepared.scenario;
    let rules = Arc::clone(prepared.economy_rules.as_ref().unwrap());
    let mut state = prepared.simulation.state().clone();
    state
        .economy
        .places
        .retain(|place| included.contains(&place.id));
    let named_before = state
        .characters
        .iter()
        .filter(|c| included.contains(&c.pop.place))
        .count();
    assert!(
        named_before > 0,
        "the authored five places contain named characters"
    );
    // The real archive only accepts dead or abroad records. Supply one-step external relatives through its read-only lookup,
    // unchanged: none is added to a pop or run by the scheduler.
    let related_ids: BTreeSet<u64> = state
        .characters
        .iter()
        .filter(|c| included.contains(&c.pop.place))
        .flat_map(|c| {
            [c.father, c.mother]
                .into_iter()
                .chain(c.spouses.iter().copied())
                .chain(c.children.iter().copied())
                .chain(c.life.pregnant_by)
        })
        .filter(|id| *id != ck_characters::UNKNOWN)
        .collect();
    let references: BTreeMap<_, _> = state
        .characters
        .iter()
        .filter(|c| !included.contains(&c.pop.place) && related_ids.contains(&c.id))
        .map(|c| (c.id, c.clone()))
        .collect();
    assert!(
        references.contains_key(&634),
        "Muirenn's father of the expected baby is a reference"
    );
    let reference_ids: BTreeSet<_> = references.keys().copied().collect();
    TEST_ARCHIVE_REFERENCES.with(|rows| *rows.borrow_mut() = references);
    state.characters.retain_test_places(&included);
    assert_eq!(state.characters.iter().count(), named_before);
    assert!(
        state
            .characters
            .iter()
            .all(|c| !reference_ids.contains(&c.id))
    );
    assert_eq!(state.economy.places.len(), 5);
    let mut tables = DayTables::build(map, Some(&rules)).unwrap();
    let filter = |table: &mut BTreeMap<String, Vec<ck_economy::NearbyPlace>>| {
        table.retain(|id, _| included.contains(id));
        for neighbours in table.values_mut() {
            neighbours.retain(|n| included.contains(&n.id));
        }
    };
    filter(&mut tables.nearby_by_place);
    filter(&mut tables.trade_by_place);
    let mut reach = marriage_reach(map, rules.lifecycle.marriage.pool.far_m);
    filter(&mut reach);
    let mut maps = JointMaps::new(map);
    filter(&mut maps.roads);
    filter(&mut maps.seas);
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut weather = WeatherData::load(&assets, map).unwrap();
    let keep: Vec<_> = weather
        .places
        .iter()
        .enumerate()
        .filter_map(|(i, (id, _, _))| included.contains(id).then_some(i))
        .collect();
    weather.places = keep.iter().map(|&i| weather.places[i].clone()).collect();
    weather.winds = keep.iter().map(|&i| weather.winds[i]).collect();
    weather.cells = keep.iter().map(|&i| weather.cells[i]).collect();
    let scheduler = gameplay_scheduler_with_rules(
        None,
        Some(Arc::clone(&rules)),
        tables.quality_by_place,
        tables.land_by_place,
        tables.shelter_by_place,
        tables.nearby_by_place,
        reach,
        tables.trade_by_place,
        place_names(map),
        Some(Arc::new(weather)),
        Some(Arc::clone(&prepared.characters_io)),
        None,
        Some(Arc::new(maps)),
        &None,
    );
    let mut simulation = Simulation::new(
        prepared.simulation.time(),
        prepared.simulation.seed(),
        state,
        scheduler,
        apply,
    );
    let end = GameTime::from_date(Date {
        year: map.start.year + 10,
        month: map.start.month,
        day: map.start.day,
        hour: map.start.hour,
    })
    .unwrap();
    ck_economy::place_movement::test_trace::start();
    let mut island_events = Vec::new();
    let mut saw_death = false;
    while simulation.time() < end {
        let date = simulation.date().unwrap();
        let tick = simulation.time();
        let errors = simulation.step().unwrap();
        assert!(errors.is_empty(), "{date:?}: {errors:?}");
        if date.hour == 12 {
            let census = named_census_rows(simulation.state(), tick).unwrap();
            for place in &simulation.state().economy.places {
                for (slot, (pop, named)) in place.pops.iter().zip(&census[&place.id]).enumerate() {
                    assert!(
                        pop.cells.without(named).is_some(),
                        "{date:?}: {} pop {slot} cannot hold its named census",
                        place.id
                    );
                }
            }
        }
        if date.hour != 12 || date.day != 1 {
            continue;
        }
        let economy = &simulation.state().economy;
        for place in &economy.places {
            for pop in &place.pops {
                let deaths = |month: &ck_economy::deaths::DemographyMonth| {
                    month.deaths.values().map(|v| v.men + v.women).sum::<u64>()
                };
                assert_eq!(
                    deaths(&pop.demography.current),
                    pop.counters.current.deaths,
                    "{date:?} {} {}",
                    place.id,
                    pop.kind
                );
                if let Some(previous) = pop.demography.months.first() {
                    assert_eq!(
                        deaths(previous),
                        pop.counters.last.deaths,
                        "{date:?} {} {}",
                        place.id,
                        pop.kind
                    );
                }
            }
        }
        for id in ["inishmurray", "skellig_michael"] {
            let place = economy.places.iter().find(|p| p.id == id).unwrap();
            let people: u64 = place.pops.iter().map(|p| p.workers + p.dependents).sum();
            let causes: BTreeMap<String, u64> = place
                .pops
                .iter()
                .flat_map(|p| {
                    p.demography
                        .months
                        .first()
                        .into_iter()
                        .flat_map(|m| m.deaths.iter())
                })
                .fold(BTreeMap::new(), |mut totals, (cause, count)| {
                    *totals.entry(cause.clone()).or_default() += count.men + count.women;
                    totals
                });
            saw_death |= causes.values().any(|count| *count > 0);
            island_events.push(format!(
                "{date:?} {id}: people={people}, previous-month deaths={causes:?}"
            ));
        }
    }
    let households = ck_economy::place_movement::test_trace::finish();
    assert!(
        !households.is_empty(),
        "the authored replay must move at least one household"
    );
    for movement in &households {
        let able = movement.original_adults.iter().copied().sum::<u64>();
        assert_eq!(
            movement.denominator, able,
            "the share uses original anonymous adults at home"
        );
        assert!(
            movement.primaries <= able && able > 0,
            "the moving share is at most one"
        );
        let free: u128 = movement.free.iter().map(|&n| u128::from(n)).sum();
        let moved: u128 = movement.moved.iter().map(|&n| u128::from(n)).sum();
        let expected =
            (free * u128::from(movement.primaries) + u128::from(able) / 2) / u128::from(able);
        assert_eq!(
            moved, expected,
            "the household is the exact total quota rounded half up"
        );
        assert!(moved <= free);
        assert!(
            movement
                .moved
                .iter()
                .zip(movement.free)
                .all(|(&n, available)| n <= available)
        );
    }
    eprintln!("CK456_AUTHORED_HOUSEHOLDS_CHECKED {}", households.len());
    assert!(
        simulation
            .state()
            .characters
            .iter()
            .all(|c| !reference_ids.contains(&c.id)),
        "reference-only people never enter the live scheduler"
    );
    let log = ck_characters::LifeLog::open(prepared.storage.path.join("LOGS")).unwrap();
    log.visit(|line| {
        assert!(
            !reference_ids.contains(&line.id) || line.date < prepared.simulation.time(),
            "reference-only person ran an event"
        );
        Ok(())
    })
    .unwrap();
    TEST_ARCHIVE_REFERENCES.with(|rows| rows.borrow_mut().clear());
    eprintln!("CK456_AUTHORED_ISLAND_EVENTS {island_events:#?}");
    assert!(saw_death, "the replay exercises at least one caused death");
}

#[test]
fn ck456_a_quiet_named_hour_does_not_open_the_archive_or_log() {
    let dir = crate::testing::Dir::new();
    let prepared = shipped_opening();
    let mut state = prepared.state;
    let rules = &prepared.rules;
    let temperature = state
        .economy
        .places
        .iter()
        .map(|place| (place.id.clone(), 140))
        .collect();
    let names = place_names(&prepared.scenario);
    let empty = dir.0.join("quiet-hour");
    fs::create_dir_all(&empty).unwrap();
    let handle = Arc::new(Mutex::new(Some(empty.clone())));
    run_named_hour(
        rules,
        &mut state,
        prepared.time,
        42,
        &temperature,
        &names,
        Some(&handle),
        &None,
    )
    .unwrap();
    assert!(
        !empty.join("ARCH").exists(),
        "a quiet hour does not open the archive"
    );
    assert!(
        !empty.join("LOGS").exists(),
        "a quiet hour does not open the log"
    );
}

#[test]
fn ck456_opening_without_figures_splits_the_population_cells() {
    let dir = crate::testing::Dir::new();
    fs::write(
        dir.0.join("scenario.toml"),
        "id='fixture'\nmap='ireland'\nlocations='locations.toml'\n",
    )
    .unwrap();
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario_dir = assets.join("scenarios/ireland-768");
    let scenario = ck_map::load_scenario(&scenario_dir).unwrap();
    let rules = Rules::load(assets.join("game/economy.toml")).unwrap();
    let (mut economy, _) = economy::starting_structural_economy(
        &assets,
        &scenario_dir,
        &scenario,
        scenario.start_seed,
    )
    .unwrap();
    let start = GameTime::from_date(Date {
        year: scenario.start.year,
        month: scenario.start.month,
        day: scenario.start.day,
        hour: scenario.start.hour,
    })
    .unwrap();
    let (characters, _) = new_game_characters(
        &dir.0,
        &scenario,
        Some(&rules),
        &mut economy,
        &dir.0,
        scenario.start_seed,
        start,
        &mut |_, _| {},
    )
    .unwrap();
    assert_eq!(characters.iter().count(), 0);
    assert!(!economy.provisional_opening);
    for pop in economy.places.iter().flat_map(|place| &place.pops) {
        assert_eq!(
            (pop.workers, pop.dependents),
            (pop.cells.workers(), pop.cells.dependents())
        );
    }
}

#[test]
fn ck467_play_seeds_diverge_and_save_replays_after_one_day() {
    struct TradeLooks;
    impl Drop for TradeLooks {
        fn drop(&mut self) {
            economy::TRADE_LOOKS.with(|flag| flag.set(false));
        }
    }
    economy::TRADE_LOOKS.with(|flag| flag.set(true));
    let _trade_looks = TradeLooks;
    let dir = crate::testing::Dir::new();
    let game = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let make = |seed| {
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
        .unwrap()
    };
    let mut a = make(42);
    let mut b = make(42);
    let mut c = make(100);
    let mut other_opening = c.simulation.state().economy.clone();
    assert_eq!(other_opening.waters.seed, 100);
    assert_eq!(a.simulation.state().economy.waters.seed, 42);
    other_opening.waters.seed = 42;
    assert_eq!(
        a.simulation.state().economy,
        other_opening,
        "opening disease and other starting economy details use the scenario seed"
    );
    let locks = fs::read_dir(game.saves.join("history/locks"))
        .unwrap()
        .count();
    assert_eq!(locks, 3, "each new game has a distinct campaign");
    for _ in 0..12 {
        for game in [&mut a, &mut b, &mut c] {
            assert!(game.simulation.step().unwrap().is_empty());
        }
    }
    let path = dir.0.join("saves/ck467.cksave");
    save_with(&a, &path, a.simulation.state().stretches.clone());
    let mut resumed = shipped_start(&dir.0, Some(&path));
    for _ in 0..12 {
        for game in [&mut a, &mut b, &mut c, &mut resumed] {
            assert!(game.simulation.step().unwrap().is_empty());
        }
    }
    let digest = a.simulation.digest().unwrap();
    assert_eq!(digest, b.simulation.digest().unwrap());
    assert_eq!(digest, resumed.simulation.digest().unwrap());
    assert_ne!(digest, c.simulation.digest().unwrap());
}

#[test]
fn opening_security_uses_finalized_headcounts_including_home_strength_threshold() {
    let source = shipped_opening();
    let rules = &source.rules;
    let economy = &source.state.economy;
    for place in &economy.places {
        let final_people: u64 = place
            .pops
            .iter()
            .map(|pop| pop.workers + pop.dependents)
            .sum();
        assert_eq!(
            place.security.snapshot_people,
            Some(final_people),
            "opening security snapshot_people at {} must match finalized headcount",
            place.id
        );
    }
    let mut resampled = economy.clone();
    let start_date = source.time.date().unwrap();
    ck_economy::security::sample_world(
        rules,
        &mut resampled,
        (start_date.year, start_date.month),
        &BTreeMap::new(),
    )
    .unwrap();
    for (actual, expected) in economy.places.iter().zip(&resampled.places) {
        for (pop_a, pop_b) in actual.pops.iter().zip(&expected.pops) {
            assert_eq!(pop_a.consumption.security_pm, pop_b.consumption.security_pm);
            assert_eq!(pop_a.consumption.security, pop_b.consumption.security);
        }
    }

    // Cross the 1,000-person home-strength threshold during character setup (999 -> 1,005).
    let start = GameTime::from_date(Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    })
    .unwrap();
    let mut state = economy.clone();
    state.places.truncate(1);
    let place_id = state.places[0].id.clone();
    let peasant_slot = state.places[0]
        .pops
        .iter()
        .position(|pop| pop.kind == "peasant")
        .unwrap();
    for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
        (pop.workers, pop.dependents) = if index == peasant_slot {
            (600, 399)
        } else {
            (0, 0)
        };
        pop.employment.fill(ck_economy::Employment::default());
    }
    for building in &mut state.places[0].buildings {
        building.employment.fill(ck_economy::Employment::default());
    }
    ck_economy::security::sample_world(rules, &mut state, (768, 10), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].security.snapshot_people, Some(999));
    assert_eq!(
        state.places[0].pops[peasant_slot].consumption.security_pm,
        500
    );

    // Provisional character setup adds 6 dependents (via the start safety net) -> 1,005 final people.
    state.begin_provisional_opening();
    for _ in 0..6 {
        state.add_start_dependent(&place_id, peasant_slot).unwrap();
    }
    let characters = ck_characters::CharacterStore::default();
    initialize_character_cells(rules, &mut state, &characters, start, &mut |_, _| {}).unwrap();
    assert_eq!(state.places[0].security.snapshot_people, Some(1005));
    assert_eq!(
        state.places[0].pops[peasant_slot].consumption.security_pm,
        550
    );
    assert_eq!(
        state.places[0].pops[peasant_slot]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers,
        vec![ck_economy::security::Modifier {
            source: ck_economy::security::ModifierSource::HomeStrength,
            amount_pm: 50,
        }]
    );
    // A new pop arriving after opening also inherits the finalized 1,005-person snapshot.
    let mut arrival = state.places[0].pops[peasant_slot].clone();
    arrival.id = ck_sim::pop_id(999);
    arrival.consumption.security_pm = 0;
    arrival.consumption.security = None;
    state.places[0].pops.push(arrival);
    let new_index = state.places[0].pops.len() - 1;
    ck_economy::security::sample_new_pop(rules, &mut state.places[0], new_index).unwrap();
    assert_eq!(state.places[0].pops[new_index].consumption.security_pm, 550);
}

#[test]
fn shipped_ninth_october_start_opens_with_october_crop_work() {
    let game = shipped_opening();
    let start = game.time.date().unwrap();
    assert_eq!((start.month, start.day, start.hour), (10, 9, 0));
    let (original, _) = crate::testing::shared_shipped_economy(game.scenario.start_seed);
    for (built, installed) in original.places.iter().zip(&game.state.economy.places) {
        for (built, installed) in built.buildings.iter().zip(&installed.buildings) {
            // Only the game has named people, who are not hired, so the hands a house or a seat gets last may differ (CK-707, CK-722).
            if matches!(built.kind.as_str(), "monastery" | "nunnery" | "demesne") {
                continue;
            }
            for (built, installed) in built.level_records.iter().zip(&installed.level_records) {
                assert_eq!(built.unpaid_work, installed.unpaid_work);
            }
        }
    }
    let mut positive = 0;
    for place in &original.places {
        for building in &place.buildings {
            for level in &building.level_records {
                if let Some(account) = level.unpaid_work.get("oats") {
                    if level.paused {
                        assert_eq!(
                            account,
                            &ck_economy::bigint::Big::default(),
                            "paused level {}",
                            level.number
                        );
                    } else {
                        positive += usize::from(account != &ck_economy::bigint::Big::default());
                    }
                }
            }
        }
    }
    assert!(positive > 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness keeps the six dated boundaries and their world totals together."
)]
fn ck519_shipped_five_day_stock_segments_reconcile() {
    fn advance_hours(
        inputs: &SchedulerInputs,
        state: &mut GameState,
        mut hour: GameTime,
        count: usize,
    ) {
        let rules = inputs.rules.as_deref().unwrap();
        for _ in 0..count {
            hour = hour.next();
            let date = hour.date().unwrap();
            if date.hour == 18 {
                let (ledger, segments) = ck_economy::run_supper(
                    rules,
                    &mut state.economy,
                    date,
                    &inputs
                        .weather
                        .as_deref()
                        .map_or_else(BTreeMap::new, WeatherData::latitudes),
                )
                .unwrap();
                assert!(
                    segments
                        .iter()
                        .all(ck_economy::daily_ledger::Segment::reconciles)
                );
                state
                    .characters
                    .run_supper_weights(
                        hour,
                        &rules.genetics,
                        &rules.lifecycle.nutrition,
                        &rules.food_energy,
                        &ledger.cell_energy,
                        &rules.body,
                        &state.economy,
                    )
                    .unwrap();
            }
            if date.hour == 0 {
                let populations = ck_characters::Ledger::new(&mut state.economy);
                state
                    .characters
                    .run_named_age_crossings(&populations, hour)
                    .unwrap();
            }
            let temperature = if let Some(weather) = inputs.weather.as_deref() {
                weather.step_lows(&mut state.lows, date);
                weather
                    .hourly(&state.lows, date)
                    .into_iter()
                    .map(|(id, (temperature, _))| (id, temperature))
                    .collect()
            } else {
                state
                    .economy
                    .places
                    .iter()
                    .map(|p| (p.id.clone(), 140))
                    .collect()
            };
            run_named_hour(
                rules,
                state,
                hour,
                42,
                &temperature,
                &inputs.place_names,
                Some(&inputs.characters_io),
                &None,
            )
            .unwrap_or_else(|error| panic!("named hour {date:?}: {error}"));
            let named = named_census_rows(state, hour).unwrap();
            ck_economy::place_hour::apply(
                rules,
                &mut state.economy,
                &ck_economy::place_hour::Inputs {
                    named: &named,
                    temperature: &temperature,
                    seed: 42,
                    when: hour,
                },
            )
            .unwrap();
        }
    }
    let dir = crate::testing::Dir::new();
    let game = shipped_start_from(&dir.0, None, (10, 28, 0));
    let inputs = SchedulerInputs::new(&game);
    let rules = inputs.rules.as_deref().unwrap();
    let mut state = game.simulation.state().clone();
    let start = GameTime::from_date(Date {
        year: 768,
        month: 10,
        day: 28,
        hour: 0,
    })
    .unwrap();
    advance_hours(&inputs, &mut state, start, 12);
    let mut saw_exchange = false;
    let mut saw_consumption = false;
    let mut saw_wages = false;
    let mut saw_rent = false;
    let mut saw_fee = false;
    let mut archive_cache = ArchiveCache::default();
    for (month, day) in [(10, 28), (10, 29), (10, 30), (10, 31), (11, 1), (11, 2)] {
        let date = Date {
            year: 768,
            month,
            day,
            hour: 12,
        };
        let when = GameTime::from_date(date).unwrap();
        let census = named_census_rows(&state, when).unwrap();
        let degree = degree_hours_for(inputs.weather.as_deref(), rules, date).unwrap();
        let latitudes = inputs
            .weather
            .as_deref()
            .map_or_else(BTreeMap::new, WeatherData::latitudes);
        let ledger = ck_economy::run_joint_daily_economy(
            rules,
            &mut state.economy,
            date,
            &ck_economy::JointDailyInputs {
                named: &census,
                quality: &inputs.quality_by_place,
                shelter: &inputs.shelter_by_place,
                recruitment: &inputs.nearby_by_place,
                disease_neighbours: &inputs.joint_maps.roads,
                disease_sea_neighbours: &inputs.joint_maps.seas,
                land: &inputs.land_by_place,
                trade: &inputs.trade_by_place,
                degree_hours: &degree,
                seed: 42,
                latitudes: &latitudes,
                marriage_law: false,
            },
        )
        .unwrap_or_else(|error| panic!("daily pass {month}/{day}: {error}"));
        let mut world = vec![0_u64; rules.goods.len()];
        for place in &ledger.places {
            let daily = place
                .daily
                .as_ref()
                .expect("each shipped place records its daily phases");
            assert!(
                daily.reconciles(day == 1),
                "{} {month}/{day}",
                place.place_id
            );
            for (total, amount) in world.iter_mut().zip(&daily.closing) {
                *total = total.checked_add(*amount).unwrap();
            }
            for segment in &daily.segments {
                use ck_economy::daily_ledger::Phase;
                match segment.phase {
                    Phase::Market => {
                        saw_exchange |= segment
                            .entered
                            .values()
                            .chain(segment.left.values())
                            .flatten()
                            .any(|amount| *amount > 0);
                    }
                    Phase::Consumption => {
                        saw_consumption |=
                            segment.left.values().flatten().any(|amount| *amount > 0);
                    }
                    Phase::Payday => {
                        saw_wages |= segment
                            .left
                            .get("wages allocated")
                            .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                    }
                    Phase::Monthly => {
                        saw_rent |= segment
                            .left
                            .get("rent paid")
                            .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                        saw_fee |= segment
                            .left
                            .get("fees paid")
                            .is_some_and(|values| values.iter().any(|amount| *amount > 0));
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(
            ledger.stock_after, world,
            "world closing stock on {month}/{day}"
        );
        if day != 1 {
            assert!(ledger.produced.iter().any(|amount| *amount > 0));
        }
        state
            .characters
            .run_noon_strength(&rules.genetics, &rules.body, &state.economy)
            .unwrap();
        state
            .characters
            .run_named_rickets(&state.economy, &rules.food_energy, 42, when)
            .unwrap();
        run_character_passes_cached(
            rules,
            &mut state,
            when,
            42,
            &inputs.reach_by_place,
            &inputs.place_names,
            Some(&inputs.characters_io),
            &mut archive_cache,
        )
        .unwrap();
        if (month, day) != (11, 2) {
            advance_hours(&inputs, &mut state, when, 24);
        }
    }
    assert!(saw_exchange && saw_consumption && saw_wages && saw_rent && saw_fee);
}

#[expect(
    clippy::too_many_lines,
    reason = "The shipped witness compares first-noon fuel and reports every place at first payday."
)]
pub(in crate::game) fn shipped_october_opening_reports_first_payday_wood_supply() {
    let dir = crate::testing::Dir::new();
    let mut game = shipped_start(&dir.0, None);
    let rules = game.economy_rules.as_ref().unwrap();
    let hardwood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let armagh = game
        .simulation
        .state()
        .economy
        .places
        .iter()
        .find(|p| p.id == "armagh")
        .unwrap();
    let land = &game.view_wiring().land_by_place["armagh"];
    let supplied = land.land_cells.get("forest").copied().unwrap_or(0) > 0
        || land.land_cells.get("bog").copied().unwrap_or(0) > 0;
    let opening: Vec<_> = armagh
        .buildings
        .iter()
        .filter(|b| b.kind == "farm" || b.kind == "monastery")
        .map(|b| (b.kind.clone(), b.stock[hardwood]))
        .collect();
    let mut first_day_short = Vec::new();
    while {
        let now = game.simulation.date().unwrap();
        now.month == 10 || (now.month == 11 && now.day == 1 && now.hour < 11)
    } {
        let errors = game.simulation.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let now = game.simulation.date().unwrap();
        if now.month == 10 && now.day == 9 && now.hour == 13 && supplied {
            let armagh = game
                .simulation
                .state()
                .economy
                .places
                .iter()
                .find(|p| p.id == "armagh")
                .unwrap();
            for (kind, amount) in &opening {
                let building = armagh.buildings.iter().find(|b| &b.kind == kind).unwrap();
                let opened = building
                    .recipe_state
                    .pantry_milli
                    .get("hardwood")
                    .copied()
                    .unwrap_or(0);
                if *amount > 0 && building.stock[hardwood] == 0 && opened == 0 {
                    first_day_short.push((kind.clone(), *amount, building.stock[hardwood]));
                }
            }
        }
    }
    while {
        let now = game.simulation.date().unwrap();
        now.month == 11 && now.day == 1 && now.hour < 13
    } {
        let errors = game.simulation.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
    }
    assert!(
        game.simulation.state().economy.places.iter().any(|place| {
            place
                .counters
                .current
                .produced
                .iter()
                .any(|amount| *amount > 0)
        }),
        "daily production must be recorded after the first payday"
    );
    let rules = game.economy_rules.as_ref().unwrap();
    let hardwood = rules
        .goods
        .iter()
        .position(|good| good.id == "hardwood")
        .unwrap();
    let mut supplied = 0_usize;
    for place in &game.simulation.state().economy.places {
        let own_cutting = place.buildings.iter().any(|building| {
            let definition = rules
                .buildings
                .iter()
                .find(|def| def.id == building.kind)
                .unwrap();
            building.level_records.iter().any(|record| {
                !record.paused
                    && definition
                        .methods
                        .get(record.method as usize)
                        .is_some_and(|method| method.id == "woodcutting")
            })
        });
        let market = place
            .last_market_orders
            .as_ref()
            .and_then(|orders| orders.sell_units.get(hardwood))
            .is_some_and(|units| *units > 0);
        let supply = if own_cutting {
            "cutting"
        } else if market {
            "market"
        } else {
            "none"
        };
        supplied += usize::from(own_cutting || market);
        println!("{} supply={}", place.id, supply);
    }
    println!(
        "total supplied={}/{}",
        supplied,
        game.simulation.state().economy.places.len()
    );
    assert!(
        first_day_short.is_empty(),
        "Armagh opening upkeep after the first noon: {first_day_short:?}"
    );
}

#[test]
fn a_shipped_game_saved_at_11_and_13_on_payday_matches_the_unbroken_game() {
    // The two saves straddle a first-of-month noon, when seasonal production and unpaid work are updated. CK-514: one game, started at 09:00 on the 1st, makes both
    // saves, 11:00 and then 13:00, and each load follows to the same hour as the game that kept going.
    let dir = crate::testing::Dir::new();
    let saves = dir.0.join("saves");
    let mut unbroken = shipped_start_on_payday_morning(&dir.0, None);
    assert!(
        !unbroken.simulation.state().economy.places.is_empty(),
        "the start has populated the economy"
    );
    let mut paydays = Vec::new();
    for hour in [11, 13] {
        while {
            let date = unbroken.simulation.date().unwrap();
            date.day != 1 || date.hour != hour
        } {
            crate::testing::assert_step_succeeds(&mut unbroken.simulation);
        }
        assert_eq!(unbroken.simulation.date().unwrap().day, 1);
        let path = saves.join(format!("payday-{hour}.cksave"));
        let state = unbroken.simulation.state().stretches.clone();
        paydays.push((hour, save_with(&unbroken, &path, state), path));
    }
    // Through three hours past the payday noon: an exchange missed after the 11:00 load, or made twice after the 13:00 load, would differ.
    for _ in 0..3 {
        crate::testing::assert_step_succeeds(&mut unbroken.simulation);
    }
    for (hour, digest, path) in paydays {
        let mut loaded = shipped_start_on_payday_morning(&dir.0, Some(&path));
        assert_eq!(loaded.simulation.digest().unwrap(), digest);
        for _ in 0..(3 + 13 - hour) {
            crate::testing::assert_step_succeeds(&mut loaded.simulation);
        }
        assert_eq!(
            loaded.simulation.digest().unwrap(),
            unbroken.simulation.digest().unwrap(),
            "saved at {hour}:00"
        );
    }
}

#[test]
fn ck490_quickload_replaces_the_cached_storage_and_follows_each_day() {
    let dir = crate::testing::Dir::new();
    let mut unbroken = shipped_start(&dir.0, None);
    let mut old = fork_shipped_opening(&dir.0, &unbroken, shipped_start);
    // Prime the two pass caches before saving and before loading into the running core.
    for _ in 0..48 {
        assert!(unbroken.simulation.step().unwrap().is_empty());
    }
    let save_path = crate::game::saves::quicksave_path(&dir.0.join("saves"));
    save_with(
        &unbroken,
        &save_path,
        unbroken.simulation.state().stretches.clone(),
    );
    for _ in 0..24 {
        assert!(old.simulation.step().unwrap().is_empty());
    }
    let handle = old.characters_io.clone();
    let old_path = handle.lock().unwrap().clone().unwrap();
    let mut playing = test_core_running(
        old,
        dir.0.join("saves"),
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|error| panic!("{error}")),
        },
    );
    playing.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    let restored_path = handle.lock().unwrap().clone().unwrap();
    assert_ne!(old_path, restored_path, "quickload replaces storage");
    for day in 1..=3 {
        for _ in 0..24 {
            assert!(unbroken.simulation.step().unwrap().is_empty());
            playing.step_for_tests();
        }
        assert_eq!(
            ck_sim::Canonical::to_bytes(playing.state()).unwrap(),
            ck_sim::Canonical::to_bytes(unbroken.simulation.state()).unwrap(),
            "state on day {day} after loading"
        );
        for name in ["ARCH", "LOGS"] {
            assert_eq!(
                fs::read(restored_path.join(name)).unwrap(),
                fs::read(unbroken.storage.path.join(name)).unwrap(),
                "{name} on day {day} after loading"
            );
        }
    }
}
