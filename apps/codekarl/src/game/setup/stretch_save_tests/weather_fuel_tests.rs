//! Wind, fuel normal year, hourly weather, low-pressure systems and stretch round-trip tests.

use super::*;

#[test]
fn real_wind_readback_uses_the_current_day() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    for (year, month, day, hour, expected) in [
        (768, 10, 9, 0, (2, "SW")),
        (769, 1, 9, 13, (4, "SW")),
        (769, 1, 10, 6, (4, "S")),
        (769, 1, 10, 12, (4, "S")),
        (769, 1, 10, 13, (4, "S")),
    ] {
        let values = weather.hourly(
            &crate::game::lows::Lows::default(),
            Date {
                year,
                month,
                day,
                hour,
            },
        );
        assert_eq!(
            values["birr"].1.as_ref().map(|(k, d)| (*k, d.as_str())),
            Some(expected)
        );
    }
    let values = weather.hourly(
        &crate::game::lows::Lows::default(),
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 0,
        },
    );
    assert!(values["birr"].1.is_some());
}

#[test]
fn fuel_normal_year_one_stays_in_its_calendar_and_starts_empty() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    let start = Date {
        year: 1,
        month: 1,
        day: 1,
        hour: 0,
    };
    let normal = weather.normal_fuel_climate(start, 140).unwrap();
    let (id, place, _) = &weather.places[0];
    let climate = &normal[id];
    assert_eq!(climate.year_days, 365);
    assert_eq!(climate.days_now, 0);
    assert_eq!(climate.month_now, 0);
    assert!(climate.months.iter().any(|value| *value > 0));
    let first = weather.daily_degree_hours(start, 140).unwrap()[id];
    assert_eq!(
        first,
        place.noon_degree_hours(&weather.rules, 0, 140).unwrap()
    );
}

#[test]
fn normal_fuel_ring_starts_with_current_month() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    let date = |month| Date {
        year: 768,
        month,
        day: 9,
        hour: 0,
    };
    let january = weather.normal_fuel_climate(date(1), 140).unwrap();
    let october = weather.normal_fuel_climate(date(10), 140).unwrap();
    for (id, jan) in &january {
        let oct = &october[id];
        let mut months = jan.months;
        let mut days = jan.month_days;
        months.rotate_left(9);
        days.rotate_left(9);
        assert_eq!(oct.months, months, "{id}");
        assert_eq!(oct.month_days, days, "{id}");
    }
}

#[test]
fn shipped_fuel_normal_year_meets_calibration_and_storage_limits() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    let rules = Rules::load(root.join("game/economy.toml")).unwrap();
    let start = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 12,
    };
    let normal = weather
        .normal_fuel_climate(start, rules.fuel_heat_base_tenths)
        .unwrap();
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == "peasant")
        .unwrap();
    let targets = |climate: &ck_economy::StartFuelClimate| {
        let dh: u64 = climate.months.iter().sum();
        let survival = kind.fuel_need_milli_day * climate.year_days
            + kind.fuel_heat_micro_per_degree_day * dh / 240_000;
        let comfort = kind.fuel_heat_micro_per_degree_day * dh * u64::from(rules.comfort_heat_pm)
            / 240_000_000;
        (survival, comfort)
    };
    let lusk = targets(&normal["lusk"]).0;
    assert!((24_090..=25_550).contains(&lusk), "Lusk survival {lusk}");
    let maximum = normal
        .values()
        .map(|c| {
            let (s, c) = targets(c);
            s + c
        })
        .max()
        .unwrap();
    eprintln!("largest S+C: hardwood {maximum}/1000 loads, peat {maximum}/700 loads");
    assert!(maximum <= 45_000, "hardwood maximum {maximum}");
    assert!(maximum <= 60 * 700, "peat maximum {maximum}");
}

#[test]
fn shipped_noon_passes_hourly_degree_hours_into_survival_need() {
    let dir = crate::testing::Dir::new();
    let mut game = shipped_start(&dir.0, None);
    let date = game.simulation.date().unwrap();
    let rules = game.economy_rules.clone().unwrap();
    let weather = game.weather.as_ref().unwrap();
    let place = &game.simulation.state().economy.places[0];
    let id = place.id.clone();
    let previous = place.dh_month_now;
    let daily = weather
        .daily_degree_hours(date, rules.fuel_heat_base_tenths)
        .unwrap()[&id];
    while game.simulation.date().unwrap().hour != 13 {
        assert!(game.simulation.step().unwrap().is_empty());
    }
    let place = &game.simulation.state().economy.places[0];
    assert_eq!(place.dh_month_now, previous + daily);
    let pop = &place.pops[0];
    let kind = rules
        .pop_types
        .iter()
        .find(|kind| kind.id == pop.kind)
        .unwrap();
    let people = u128::from(pop.workers) + u128::from(pop.dependents);
    let need = people * u128::from(kind.fuel_need_milli_day)
        + people * u128::from(kind.fuel_heat_micro_per_degree_day) * u128::from(daily) / 240_000;
    assert_eq!(u128::from(pop.consumption.fuel_need_month), need);
}

#[test]
fn birr_wind_at_noon_survives_real_save_and_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let actual = WeatherData::load(&root, &scenario).unwrap();
    let birr = scenario
        .locations
        .iter()
        .position(|p| p.id == "birr")
        .unwrap();
    let monthly = actual.winds[birr].unwrap();
    for (year, month, day, hour, expected) in [
        (768, 10, 9, 0, (2, "SW")),
        (769, 1, 9, 13, (4, "SW")),
        (769, 1, 10, 6, (4, "SW")),
        (769, 1, 10, 12, (4, "SW")),
        (769, 1, 10, 13, (4, "S")),
    ] {
        let dir = crate::testing::Dir::new();
        let (game, mut prepared) = fixture(&dir.0);
        let rules = ck_sim::weather::WeatherRules::parse(include_str!(
            "../../../../../../assets/game/weather.toml"
        ))
        .unwrap();
        let place = ck_sim::weather::WeatherPlace {
            latitude_e4: 531_000,
            longitude_e4: -79_000,
            mean: 94,
            half_range: 44,
            nearness: 170,
            phase: 650,
        };
        let expected_year = place.expected_year(&rules, 768).unwrap();
        let count = prepared.scenario.locations.len();
        let places = prepared
            .scenario
            .locations
            .iter()
            .map(|location| (location.id.clone(), place, expected_year))
            .collect();
        prepared.weather = Some(Arc::new(WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules,
            places,
            winds: vec![Some(monthly); count],
            cells: vec![],
        }));
        let date = Date {
            year,
            month,
            day,
            hour,
        };
        prepared.simulation = Simulation::new(
            GameTime::from_date(date).unwrap(),
            42,
            prepared.simulation.state().clone(),
            Scheduler::new(),
            apply,
        );
        let mut core = test_core(
            prepared,
            game.saves,
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|error| panic!("{error}")),
            },
        );
        let wind = |core: &Core<GameState, GameCommand>| {
            core.snapshot().economy.unwrap().places[0]
                .wind
                .clone()
                .unwrap()
        };
        assert_eq!(wind(&core), (expected.0, expected.1.to_owned()));
        core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(wind(&core), (expected.0, expected.1.to_owned()));
    }
}

#[test]
fn hourly_weather_reads_the_current_hour() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    let date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 6,
    };
    let next = Date { hour: 7, ..date };
    let lows = crate::game::lows::Lows::default();
    let first = weather.hourly(&lows, date);
    let second = weather.hourly(&lows, next);
    let birr = weather.places.iter().position(|p| p.0 == "birr").unwrap();
    let day = ck_sim::weather::julian_day(768, 10, 9) - ck_sim::weather::julian_day(1, 1, 1);
    assert_eq!(
        first["birr"].0,
        weather.places[birr].1.hour(&weather.rules, day, 6).unwrap()
    );
    assert_eq!(
        second["birr"].0,
        weather.places[birr].1.hour(&weather.rules, day, 7).unwrap()
    );
    assert_ne!(first["birr"].0, second["birr"].0);
}

#[test]
fn hourly_temperature_keeps_the_latest_noon_month() {
    let rules = ck_sim::weather::WeatherRules::parse(include_str!(
        "../../../../../../assets/game/weather.toml"
    ))
    .unwrap();
    let coast = ck_sim::weather::WeatherPlace {
        latitude_e4: 519_000,
        longitude_e4: -103_000,
        mean: 109,
        half_range: 40,
        nearness: 1000,
        phase: 650,
    };
    let expected = coast.expected_year(&rules, 768).unwrap();
    let weather = WeatherData {
        steering_cache: Arc::default(),
        backdrop: None,
        rules,
        places: vec![("coast".to_owned(), coast, expected)],
        winds: vec![],
        cells: vec![],
    };
    for (hour, value) in [
        (0, (128, 9, 135)),
        (12, (128, 9, 135)),
        (13, (127, 10, 117)),
    ] {
        let mut view = view::EconomyView {
            places: vec![view::PlaceView::default()],
            ..Default::default()
        };
        weather.add_to_view(
            &mut view,
            Date {
                year: 768,
                month: 10,
                day: 1,
                hour,
            },
        );
        assert_eq!(view.places[0].temperature, Some(value));
        let date = Date {
            year: 768,
            month: 10,
            day: 1,
            hour,
        };
        let day = ck_sim::weather::julian_day(768, 10, 1) - ck_sim::weather::julian_day(1, 1, 1);
        assert_eq!(
            weather.hourly(&crate::game::lows::Lows::default(), date)["coast"].0,
            coast.hour(&weather.rules, day, i64::from(hour)).unwrap()
        );
    }
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Weather view test checks noon cutoff, save/load, and no-backdrop wind omission."
)]
fn weather_view_survives_save_load_at_the_noon_cutoff() {
    for (opening_hour, expected) in [
        (0, (128, 9, 135)),
        (12, (128, 9, 135)),
        (13, (127, 10, 117)),
    ] {
        let dir = crate::testing::Dir::new();
        let (game, mut prepared) = fixture(&dir.0);
        let rules = ck_sim::weather::WeatherRules::parse(include_str!(
            "../../../../../../assets/game/weather.toml"
        ))
        .unwrap();
        let place = ck_sim::weather::WeatherPlace {
            latitude_e4: 519_000,
            longitude_e4: -103_000,
            mean: 109,
            half_range: 40,
            nearness: 1000,
            phase: 650,
        };
        let year = place.expected_year(&rules, 768).unwrap();
        let places = prepared
            .scenario
            .locations
            .iter()
            .map(|location| (location.id.clone(), place, year))
            .collect();
        prepared.weather = Some(Arc::new(WeatherData {
            steering_cache: Arc::default(),
            backdrop: None,
            rules,
            places,
            winds: vec![Some([(100, 100, 101_000); 12]); prepared.scenario.locations.len()],
            cells: vec![],
        }));
        let date = Date {
            year: 768,
            month: 10,
            day: 1,
            hour: opening_hour,
        };
        prepared.simulation = Simulation::new(
            GameTime::from_date(date).unwrap(),
            42,
            prepared.simulation.state().clone(),
            Scheduler::new(),
            apply,
        );
        let mut core = test_core(
            prepared,
            game.saves,
            Outputs {
                log: Box::new(|_, _| {}),
                publish: Box::new(|_| {}),
                fail: Box::new(|error| panic!("{error}")),
            },
        );
        let temp = |core: &Core<GameState, GameCommand>| {
            core.snapshot().economy.unwrap().places[0]
                .temperature
                .unwrap()
        };
        assert_eq!(temp(&core), expected);
        let wind = |core: &Core<GameState, GameCommand>| {
            core.snapshot().economy.unwrap().places[0].wind.clone()
        };
        assert_eq!(wind(&core), Some((3, "SW".to_owned())));
        // Without a backdrop and cell coordinates, hourly snapshot wind stays None even if
        // synthetic monthly winds are populated for the economy view.
        assert!(
            core.snapshot()
                .weather
                .values()
                .all(|(_, hourly_wind)| hourly_wind.is_none())
        );
        core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
        core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
        assert_eq!(temp(&core), expected);
        assert_eq!(wind(&core), Some((3, "SW".to_owned())));
        // Without a backdrop and cell coordinates, hourly snapshot wind stays None even if
        // synthetic monthly winds are populated for the economy view.
        assert!(
            core.snapshot()
                .weather
                .values()
                .all(|(_, hourly_wind)| hourly_wind.is_none())
        );
        if opening_hour == 0 {
            core.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
            for hour in 1..=13 {
                core.run_wake(Duration::from_secs(hour), &mut || None);
                if hour >= 11 {
                    let expected = if hour <= 12 {
                        (128, 9, 135)
                    } else {
                        (127, 10, 117)
                    };
                    assert_eq!(temp(&core), expected);
                    core.dispatch(
                        Message::Control(Control::Quicksave),
                        Duration::from_secs(hour),
                    );
                    core.dispatch(
                        Message::Control(Control::Quickload),
                        Duration::from_secs(hour),
                    );
                    assert_eq!(temp(&core), expected);
                    core.dispatch(
                        Message::Control(Control::TogglePause),
                        Duration::from_secs(hour),
                    );
                }
            }
        }
    }
}

#[test]
fn weather_first_view_and_later_load_keep_the_start_year() {
    let rules = ck_sim::weather::WeatherRules::parse(include_str!(
        "../../../../../../assets/game/weather.toml"
    ))
    .unwrap();
    let north = ck_sim::weather::WeatherPlace {
        latitude_e4: 700_000,
        longitude_e4: 250_000,
        mean: -20,
        half_range: 150,
        nearness: 600,
        phase: 650,
    };
    let expected = north.expected_year(&rules, 1).unwrap();
    let weather = WeatherData {
        steering_cache: Arc::default(),
        backdrop: None,
        rules,
        places: vec![("north".into(), north, expected)],
        winds: vec![],
        cells: vec![],
    };
    let mut view = view::EconomyView {
        places: vec![view::PlaceView::default()],
        ..Default::default()
    };
    weather.add_to_view(
        &mut view,
        Date {
            year: 1,
            month: 1,
            day: 1,
            hour: 0,
        },
    );
    assert_eq!(view.places[0].temperature, Some((-146, 12, -121)));

    let dir = crate::testing::Dir::new();
    let (game, mut prepared) = fixture(&dir.0);
    let rules = ck_sim::weather::WeatherRules::parse(include_str!(
        "../../../../../../assets/game/weather.toml"
    ))
    .unwrap();
    let coast = ck_sim::weather::WeatherPlace {
        latitude_e4: 519_000,
        longitude_e4: -103_000,
        mean: 109,
        half_range: 40,
        nearness: 1000,
        phase: 650,
    };
    let expected = coast.expected_year(&rules, 768).unwrap();
    let places = prepared
        .scenario
        .locations
        .iter()
        .map(|location| (location.id.clone(), coast, expected))
        .collect();
    prepared.weather = Some(Arc::new(WeatherData {
        steering_cache: Arc::default(),
        backdrop: None,
        rules,
        places,
        winds: vec![],
        cells: vec![],
    }));
    let date = Date {
        year: 769,
        month: 10,
        day: 1,
        hour: 13,
    };
    prepared.simulation = Simulation::new(
        GameTime::from_date(date).unwrap(),
        42,
        prepared.simulation.state().clone(),
        Scheduler::new(),
        apply,
    );
    let mut core = test_core(
        prepared,
        game.saves,
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|error| panic!("{error}")),
        },
    );
    let before = core.snapshot().economy.unwrap().places[0]
        .temperature
        .unwrap();
    assert_eq!((before.1, before.2), (10, 117));
    core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
    core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    assert_eq!(
        core.snapshot().economy.unwrap().places[0].temperature,
        Some(before)
    );
}

#[test]
fn ireland_weather_expected_year_matches_the_climate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let scenario = ck_map::load_scenario(root.join("scenarios/ireland-768")).unwrap();
    let weather = WeatherData::load(&root, &scenario).unwrap();
    assert_eq!(weather.places.len(), scenario.locations.len());
    for (id, place, year) in weather.places {
        let warmest = *year.iter().max().unwrap();
        let coldest = *year.iter().min().unwrap();
        assert!(year[6] == warmest || year[7] == warmest, "{id}: {year:?}");
        assert!(year[0] == coldest || year[1] == coldest, "{id}: {year:?}");
        assert!(
            (year.iter().sum::<i64>() - place.mean * 12).abs() <= 36,
            "{id}: {year:?}"
        );
    }
}

#[test]
#[ignore = "year-scale: steps a fixture year twice; it runs only in the methods.year group, and only when the owner asks for it"]
fn adding_daily_weather_keeps_a_year_of_economy_identical() {
    let dir = crate::testing::Dir::new();
    let (_, prepared) = fixture(&dir.0);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let rules = Arc::new(Rules::load(root.join("game/economy.toml")).unwrap());
    let weather_rules = ck_sim::weather::WeatherRules::parse(
        &fs::read_to_string(root.join("game/weather.toml")).unwrap(),
    )
    .unwrap();
    let place = ck_sim::weather::WeatherPlace {
        latitude_e4: 531_000,
        longitude_e4: -79_000,
        mean: 94,
        half_range: 44,
        nearness: 170,
        phase: 650,
    };
    let expected = place.expected_year(&weather_rules, 768).unwrap();
    let weather = Arc::new(WeatherData {
        steering_cache: Arc::default(),
        backdrop: None,
        rules: weather_rules,
        places: vec![("fixture".into(), place, expected)],
        winds: vec![],
        cells: vec![],
    });
    let scheduler = |data| {
        gameplay_scheduler_with_rules(
            None,
            Some(Arc::clone(&rules)),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            data,
            None,
            None,
            None,
            &None,
        )
    };
    let mut baseline = Simulation::<GameState, GameCommand>::new(
        prepared.simulation.time(),
        42,
        prepared.simulation.state().clone(),
        scheduler(None),
        apply,
    );
    let mut with_weather = Simulation::<GameState, GameCommand>::new(
        prepared.simulation.time(),
        42,
        prepared.simulation.state().clone(),
        scheduler(Some(weather)),
        apply,
    );
    for _ in 0..(366 * 24) {
        assert!(baseline.step().unwrap().is_empty());
        assert!(with_weather.step().unwrap().is_empty());
    }
    assert_eq!(baseline.digest().unwrap(), with_weather.digest().unwrap());
    assert_eq!(baseline.state().economy, with_weather.state().economy);
}

#[test]
#[ignore = "year-scale: steps a fixture year; it runs only in the methods.year group, and only when the owner asks for it"]
fn fixture_stretches_remain_unchanged_through_the_real_daily_and_monthly_systems() {
    let dir = crate::testing::Dir::new();
    let (_, prepared) = fixture(&dir.0);
    let initial = prepared.simulation.state().clone();
    let stretches = initial.stretches.clone();
    assert!(!stretches.is_empty());
    let rules =
        Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
            .unwrap();
    let scheduler = gameplay_scheduler_with_rules(
        None,
        Some(Arc::new(rules)),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeMap::new(),
        None,
        prepared.storage.handle.clone(),
        None,
        None,
        &None,
    );
    let mut game = Simulation::<GameState, GameCommand>::new(
        prepared.simulation.time(),
        prepared.simulation.seed(),
        initial,
        scheduler,
        apply,
    );
    let start = game.date().unwrap();
    let mut crossed_month = false;
    while game.date().unwrap().year == start.year {
        let errors = game.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        if game.date().unwrap().month != start.month {
            crossed_month = true;
            assert_eq!(game.state().stretches, stretches);
        }
    }
    assert!(crossed_month);
    let target_year = game.date().unwrap().year;
    while game.date().unwrap().year == target_year
        && (
            game.date().unwrap().month,
            game.date().unwrap().day,
            game.date().unwrap().hour,
        ) != (start.month, start.day, start.hour)
    {
        let errors = game.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
    }
    assert_eq!(game.date().unwrap().year, start.year + 1);
    assert_eq!(
        (
            game.date().unwrap().month,
            game.date().unwrap().day,
            game.date().unwrap().hour
        ),
        (start.month, start.day, start.hour)
    );
    assert_eq!(game.state().stretches, stretches);
}

#[test]
fn mixed_stretches_round_trip_and_saves_bracket_noon() {
    let dir = crate::testing::Dir::new();
    let (game, mut prepared) = fixture(&dir.0);
    let path = crate::game::saves::quicksave_path(&game.saves);
    let mut mixed = prepared.simulation.state().stretches.clone();
    let ids: Vec<_> = mixed.keys().copied().collect();
    for (id, category, level, condition) in [
        (ids[0], 1, 1, 0),
        (ids[1], 1, 1, 437),
        (ids[2], 0, 4, 1000),
        (ids[3], 0, 0, 600),
    ] {
        mixed.insert(
            id,
            StretchState {
                category,
                level,
                condition,
            },
        );
    }
    let digest = save_with(&prepared, &path, mixed.clone());
    let load = || {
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
        .unwrap()
    };
    let loaded = load();
    assert_eq!(loaded.simulation.state().stretches, mixed);
    assert_eq!(loaded.simulation.digest().unwrap(), digest);
    for hour in [11, 13] {
        while prepared.simulation.date().unwrap().hour != hour {
            crate::testing::assert_step_succeeds(&mut prepared.simulation);
        }
        let state = prepared.simulation.state().stretches.clone();
        let digest = save_with(&prepared, &path, state.clone());
        let mut loaded = load();
        assert_eq!(loaded.simulation.digest().unwrap(), digest);
        assert_eq!(loaded.simulation.state().stretches, state);
        for _ in 0..24 {
            crate::testing::assert_step_succeeds(&mut prepared.simulation);
            crate::testing::assert_step_succeeds(&mut loaded.simulation);
        }
        assert_eq!(
            loaded.simulation.digest().unwrap(),
            prepared.simulation.digest().unwrap()
        );
    }
}

#[test]
fn hourly_low_wind_survives_a_real_save_and_load() {
    let dir = crate::testing::Dir::new();
    let mut prepared = shipped_start(&dir.0, None);
    let weather = Arc::clone(prepared.weather.as_ref().unwrap());
    let field =
        crate::game::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
            .unwrap();
    let mut state = prepared.simulation.state().clone();
    field
        .place(&mut state.lows, 22833 - 105, 15538 - 105, 300_000, 6000)
        .unwrap();
    let date = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 6,
    };
    let scheduler = move || {
        let mut scheduler = Scheduler::<GameState>::new();
        let weather = Arc::clone(&weather);
        scheduler
            .register("weather.hourly", Cadence::Hourly, move |state, tick| {
                weather.step_lows(&mut state.lows, tick.date());
                Ok(())
            })
            .unwrap();
        scheduler
    };
    prepared.simulation = Simulation::new(
        GameTime::from_date(date).unwrap(),
        42,
        state,
        scheduler(),
        apply,
    );
    let mut core = core_over(
        prepared,
        dir.0.join("saves"),
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|error| panic!("{error}")),
        },
        scheduler,
    );
    let first = core.snapshot();
    assert_eq!(first.weather["birr"].1, Some((18, "S".into())));
    core.dispatch(Message::Control(Control::Quicksave), Duration::ZERO);
    core.dispatch(Message::Control(Control::TogglePause), Duration::ZERO);
    core.run_wake(Duration::from_secs(1), &mut || None);
    let second = core.snapshot();
    assert_eq!(second.date.hour, 7);
    assert_eq!(second.economy_revision, first.economy_revision);
    assert_eq!(second.weather["birr"].1, Some((16, "SW".into())));
    core.dispatch(Message::Control(Control::Quickload), Duration::from_secs(1));
    let loaded = core.snapshot();
    assert_eq!(loaded.date.hour, 6);
    assert_eq!(loaded.weather["birr"], first.weather["birr"]);
}

#[test]
fn trial_a_six_hour_save_resumes_the_same_low() {
    let dir = crate::testing::Dir::new();
    let source = shipped_start(&dir.0, None);
    let weather = source.weather.as_ref().unwrap();
    let field =
        crate::game::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
            .unwrap();
    let mut save = source.simulation.save(source.identity.meta(42));
    field
        .place(&mut save.state.lows, 21361, 15777, 500_000, 3000)
        .unwrap();
    for _ in 0..6 {
        field.step(&mut save.state.lows, 769, 1, 7);
    }
    assert_eq!(
        (save.state.lows.entries[0].x, save.state.lows.entries[0].y),
        (21_769_841, 15_530_381)
    );
    save.time = GameTime::from_date(Date {
        year: 769,
        month: 1,
        day: 3,
        hour: 6,
    })
    .unwrap();
    // The weather trial constructs a new synthetic clock without running the economy.
    save.state.economy.supper = ck_economy::SupperState::default();
    ck_economy::initialize_supper(
        source.economy_rules.as_deref().unwrap(),
        &mut save.state.economy,
        save.time.hours(),
    )
    .unwrap();
    let mut expected = save.state.lows.clone();
    let path = crate::game::saves::quicksave_path(&dir.0.join("saves"));
    write_save(&source, &save, &path);
    let mut loaded = shipped_start(&dir.0, Some(&path));
    assert_eq!(loaded.simulation.state().lows, expected);
    field.step(&mut expected, 769, 1, 7);
    // The fixture moves only the saved clock, leaving the population cells 86 days behind.
    // demography.hour refuses that census mismatch; this test exercises the low's resumed motion.
    let errors = loaded.simulation.step().unwrap();
    assert!(
        errors.iter().all(|error| error.system == "demography.hour"),
        "unexpected system errors on weather trial step: {errors:?}"
    );
    assert_eq!(loaded.simulation.state().lows, expected);
}

#[test]
fn placed_low_follows_clock_and_both_load_paths() {
    let dir = crate::testing::Dir::new();
    let source = shipped_start(&dir.0, None);
    assert_eq!(
        hashes::rules_hash(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap(),
        "6de0085515cad8cc"
    );
    let mut save = source.simulation.save(source.identity.meta(42));
    let weather = source.weather.as_ref().unwrap();
    let field =
        crate::game::wind::WindField::new(weather.backdrop.as_ref().unwrap(), &weather.rules)
            .unwrap();
    field
        .place(&mut save.state.lows, 21361, 15777, 500_000, 3000)
        .unwrap();
    assert_eq!(
        crate::game::wind::display(save.state.lows.entries[0].strongest, 0).0,
        45
    );
    let path = crate::game::saves::quicksave_path(&dir.0.join("saves"));
    write_save(&source, &save, &path);
    let mut game = shipped_start(&dir.0, Some(&path));
    let game_config = GameConfig {
        scenario: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/scenarios/ireland-768"),
        saves: dir.0.join("saves"),
        events_fixture: None,
    };
    let mut loaded = None;
    for (hour, expected) in [
        (7, (21_731_229, 15_643_875)),
        (12, (21_997_712, 15_588_624)),
        (13, (22_052_089, 15_578_602)),
    ] {
        while game.simulation.date().unwrap().hour != hour {
            crate::testing::assert_step_succeeds(&mut game.simulation);
        }
        let low = &game.simulation.state().lows.entries[0];
        assert_eq!((low.x, low.y), expected);
        let view = view_builder(game.view_wiring())(
            game.simulation.state(),
            game.simulation.date().unwrap(),
        );
        assert_eq!(
            view.places
                .iter()
                .find(|p| p.id == "birr")
                .unwrap()
                .wind
                .as_ref()
                .unwrap(),
            &(2, "SW".to_owned())
        );
        if hour == 7 {
            loaded = Some(load_both_ways(
                &dir.0,
                &game_config,
                &game,
                "weather",
                shipped_start,
            ));
        } else {
            follow_to(
                loaded.as_mut().unwrap(),
                &game,
                game.simulation.date().unwrap(),
            );
        }
    }
    let end = Date {
        year: 768,
        month: 10,
        day: 10,
        hour: 0,
    };
    while game.simulation.date().unwrap() != end {
        crate::testing::assert_step_succeeds(&mut game.simulation);
    }
    follow_to(loaded.as_mut().unwrap(), &game, end);
    let low = &game.simulation.state().lows.entries[0];
    assert_eq!((low.x, low.y), (22_589_673, 15_510_428));
    let view = view_builder(game.view_wiring())(game.simulation.state(), end);
    assert_eq!(
        view.places
            .iter()
            .find(|p| p.id == "birr")
            .unwrap()
            .wind
            .as_ref()
            .unwrap(),
        &(2, "SW".to_owned())
    );
}
