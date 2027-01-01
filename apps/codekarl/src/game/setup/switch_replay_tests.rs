//! CK-409: a small game of one place, five years of its daily system with levels that switch,
//! saved at named points and loaded both ways, each loaded game stepped in lockstep with the unbroken one.

use super::*;
use ck_economy::{ScenarioEconomy, StartDefaults, StartLocation, StartOverride, starting_state};
use ck_sim::{GameTime, Scheduler};
use std::{fs, time::Duration};

use crate::game::{
    controls::Control,
    core::{Core, Message, Outputs, Rebuild},
    tests::identity,
};

fn rules() -> Rules {
    Rules::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/game/economy.toml"))
        .unwrap()
}

fn land() -> ck_economy::LandCounts {
    ck_economy::LandCounts {
        land_cells: BTreeMap::from([
            ("pasture".to_owned(), 40),
            ("forest".to_owned(), 12),
            ("bog".to_owned(), 6),
        ]),
        fertility_pm: BTreeMap::from([("pasture".to_owned(), 24_000)]),
        fertile_cells: 40,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".to_owned(), 40)]),
        sea: 1,
        ..Default::default()
    }
}

/// One fort of 400 peasants and 20 monks, with a farm of fourteen levels and monastery of four, every level at sea and no animals:
/// the place wants oats, so the farm can switch after its winter look while the monastery retains its authored methods.
#[expect(
    clippy::too_many_lines,
    reason = "The authored fort is one literal of the scenario's data."
)]
fn fort(rules: &Rules) -> ck_economy::EconomyState {
    let data = ScenarioEconomy {
        building_forms: BTreeMap::new(),
        stone_built: Vec::new(),
        horses_always: Vec::new(),
        defaults: BTreeMap::from([(
            "ringfort".to_owned(),
            BTreeMap::from([(
                "1".to_owned(),
                StartDefaults {
                    peasants: 400,
                    clergy: 20,
                    labourers: 0,
                    farm_levels: 14,
                    monastery_levels: 4,
                    storehouse_levels: 1,
                    wright_levels: 0,
                },
            )]),
        )]),
        places: BTreeMap::from([(
            "fort".to_owned(),
            StartOverride {
                culture: Some("ulaid".to_owned()),
                religion: Some("christianity".to_owned()),
                clergy_culture: Some("ulaid".to_owned()),
                clergy_religion: Some("christianity".to_owned()),
                ..StartOverride::default()
            },
        )]),
        nobles: BTreeMap::new(),
        opening_contracts: Vec::new(),
    };
    let (mut state, _) = starting_state(
        rules,
        &data,
        &[StartLocation {
            id: "fort".to_owned(),
            kind: "ringfort".to_owned(),
            size: 1,
            latitude_e4: 530_000,
            land: land(),
        }],
        1,
    )
    .unwrap();
    for building in state.places[0]
        .buildings
        .iter_mut()
        .filter(|b| ["farm", "monastery"].contains(&b.kind.as_str()) && !b.level_records.is_empty())
    {
        let definition = rules
            .buildings
            .iter()
            .find(|b| b.id == building.kind)
            .unwrap();
        for record in &mut building.level_records {
            record.method = 1;
            record.ground = None;
            record.paydays = ck_economy::MATURE_PAYDAYS;
            record.unpaid_work.clear();
        }
        building.method_levels = vec![0; definition.methods.len()];
        building.method_levels[1] = building.levels;
        building.units = building.levels * definition.methods[1].size_units;
        building.herds.fill(0);
        building.recipe_state.fleece.clear();
        (building.method_suitability, building.herd_grazing_sums) =
            ck_economy::derive_level_sums(rules, definition, &building.level_records).unwrap();
    }
    let place = &mut state.places[0];
    for index in 0..place.buildings.len() {
        if !["farm", "monastery"].contains(&place.buildings[index].kind.as_str()) {
            continue;
        }
        for pop in 0..place.pops.len() {
            let workers =
                if place.buildings[index].kind == "farm" && place.pops[pop].kind == "peasant" {
                    place.pops[pop].workers.min(6)
                } else {
                    0
                };
            let employment = ck_economy::Employment {
                sex_jobs: if workers == 0 {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([(
                        "peasant_labour".into(),
                        ck_economy::SexCounts {
                            men: workers,
                            women: 0,
                        },
                    )])
                },
                jobs: if workers == 0 {
                    BTreeMap::new()
                } else {
                    BTreeMap::from([("peasant_labour".into(), workers)])
                },
                workers,
                labour: BTreeMap::new(),
            };
            place.buildings[index].employment[pop] = employment.clone();
            place.pops[pop].employment[index] = employment;
        }
    }
    state
}

fn initialized_fort(rules: &Rules, start: GameTime) -> ck_economy::EconomyState {
    let mut state = fort(rules);
    initialize_fort(rules, &mut state, start);
    state
}

fn initialize_fort(rules: &Rules, state: &mut ck_economy::EconomyState, start: GameTime) {
    let characters = ck_characters::CharacterStore::default();
    initialize_character_cells(rules, state, &characters, start, &mut |_, _| {}).unwrap();
    seed_disease_with_ports(rules, &BTreeMap::new(), state, &characters, 42, start).unwrap();
    ck_economy::place_hour::opening(rules, state, start.date().unwrap().hour).unwrap();
    ck_economy::initialize_supper(rules, state, start.hours()).unwrap();
}

/// The scheduler the running game builds, for this one place.
fn scheduler_source(rules: &Arc<Rules>) -> Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync> {
    let rules = Arc::clone(rules);
    let land = BTreeMap::from([("fort".to_owned(), land())]);
    let quality = BTreeMap::from([(
        "fort".to_owned(),
        ck_economy::FarmlandQuality::of(&land["fort"]).unwrap(),
    )]);
    let shelter = BTreeMap::from([(
        "fort".to_owned(),
        ck_economy::natural_shelter(&rules, &land["fort"]).unwrap(),
    )]);
    let names = BTreeMap::from([("fort".to_owned(), "Fort".to_owned())]);
    Arc::new(move || {
        gameplay_scheduler_with_rules(
            None,
            Some(Arc::clone(&rules)),
            quality.clone(),
            land.clone(),
            shelter.clone(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            names.clone(),
            None,
            None,
            None,
            None,
            &None,
        )
    })
}

fn new_game(
    rules: &Arc<Rules>,
    make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
) -> Simulation<GameState, GameCommand> {
    let start = GameTime::from_date(Date {
        year: 768,
        month: 1,
        day: 2,
        hour: 0,
    })
    .unwrap();
    Simulation::new(
        start,
        42,
        GameState {
            economy: initialized_fort(rules, start),
            characters: ck_characters::CharacterStore::default(),
            stretches: BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        },
        make(),
        apply,
    )
}

/// The load checks of both load paths, on a state and the date of its tick.
fn level_checks(rules: &Rules, state: &GameState, date: Date) -> Result<(), String> {
    ck_economy::validate_level_records(rules, &state.economy)?;
    ck_economy::validate_switch_years(&state.economy, date.year, date.month)
}

/// A start from the saved bytes: the checks of a start, then the simulation.
fn started(
    rules: &Arc<Rules>,
    make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
    bytes: &[u8],
) -> Simulation<GameState, GameCommand> {
    let identity = identity("aa");
    let save = Save::<GameState>::from_bytes(bytes, &identity.expected()).unwrap();
    let date = save.time.date().unwrap();
    level_checks(rules, &save.state, date).unwrap();
    Simulation::from_save(save, make(), apply).unwrap()
}

/// A load during play of the saved bytes, into a core that runs the game's own systems.
fn playing(
    rules: &Arc<Rules>,
    make: &Arc<dyn Fn() -> Scheduler<GameState> + Send + Sync>,
    bytes: &[u8],
) -> Core<GameState, GameCommand> {
    let dir = crate::testing::Dir::new();
    let saves = dir.0.join("saves");
    let path = super::super::saves::quicksave_path(&saves);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    let (for_scheduler, for_checks) = (Arc::clone(make), Arc::clone(rules));
    let mut core = Core::new_with_views_and_layers(
        new_game(rules, make),
        identity("aa"),
        saves,
        Rebuild {
            scheduler: Box::new(move || for_scheduler()),
            reset: Box::new(|_| {}),
            apply,
        },
        Outputs {
            log: Box::new(|_, _| {}),
            publish: Box::new(|_| {}),
            fail: Box::new(|e| panic!("{e}")),
        },
        None,
        ck_sim::MapLayers::default(),
    )
    .with_state_validation(move |state: &mut GameState, date| {
        level_checks(&for_checks, state, date)
    });
    core.dispatch(Message::Control(Control::Quickload), Duration::ZERO);
    // The temporary directory outlives the load: the core has read the file.
    drop(dir);
    core
}

struct Branch {
    label: String,
    started: Simulation<GameState, GameCommand>,
    playing: Core<GameState, GameCommand>,
}

type MethodSnapshot = (usize, u32, u32, Option<(u16, u8)>);

fn methods(state: &GameState) -> Vec<MethodSnapshot> {
    let mut all = Vec::new();
    for (index, building) in state.economy.places[0].buildings.iter().enumerate() {
        for record in &building.level_records {
            all.push((index, record.number, record.method, record.last_switch));
        }
    }
    all
}

#[test]
#[ignore = "year-scale: steps five years of a ringfort fixture; it runs only in the methods.year group, and only when the owner asks for it"]
#[expect(
    clippy::too_many_lines,
    reason = "One replay is saved at each named point, loaded both ways and compared tick by tick."
)]
fn five_years_of_switching_saved_at_the_named_points_follow_the_unbroken_game_by_both_load_paths() {
    let rules = Arc::new(rules());
    let make = scheduler_source(&rules);
    let mut unbroken = new_game(&rules, &make);
    let save = |game: &Simulation<GameState, GameCommand>| {
        game.save(identity("aa").meta(42)).to_bytes().unwrap()
    };
    let end = GameTime::from_date(Date {
        year: 773,
        month: 1,
        day: 2,
        hour: 13,
    })
    .unwrap();
    let mut branches: Vec<Branch> = Vec::new();
    let mut candidate: Option<Vec<u8>> = None;
    let mut found = false;
    let mut year_end_done = [false; 3];
    let mut moves: Vec<(Date, usize, u32, u32, u32)> = Vec::new();
    let mut snapshot = methods(unbroken.state());
    while unbroken.time() < end {
        let now = unbroken.date().unwrap();
        // The named points. Before the first move has been found, each 1st at 11:00 is kept in case that noon moves a level.
        if !found && now.day == 1 && now.hour == 11 {
            candidate = Some(save(&unbroken));
        }
        let errors = unbroken.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let after = unbroken.date().unwrap();
        // Every loaded game taken so far steps with the unbroken one, and holds its state after every tick.
        for branch in &mut branches {
            let errors = branch.started.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            branch.playing.step_for_tests();
            let digest = unbroken.digest().unwrap();
            assert_eq!(
                branch.started.digest().unwrap(),
                digest,
                "{}: a start from the save, at {after:?}",
                branch.label
            );
            assert_eq!(
                branch.playing.digest(),
                digest,
                "{}: a load during play, at {after:?}",
                branch.label
            );
        }
        let current = methods(unbroken.state());
        if after.hour == 13 && after.day == 1 {
            for (was, is) in snapshot.iter().zip(&current) {
                if was.2 != is.2 {
                    moves.push((after, is.0, is.1, was.2, is.2));
                }
            }
            snapshot.clone_from(&current);
        }
        let take = |label: &str, bytes: Vec<u8>, branches: &mut Vec<Branch>| {
            branches.push(Branch {
                label: label.to_owned(),
                started: started(&rules, &make, &bytes),
                playing: playing(&rules, &make, &bytes),
            });
        };
        if !found && after.day == 1 && after.hour == 13 && !moves.is_empty() {
            found = true;
            // The 11:00 save is stepped through the noon that moved the level, and holds the unbroken game's state after it.
            let at_eleven = candidate.take().unwrap();
            take(
                "11:00 on the first 1st with a move",
                at_eleven,
                &mut branches,
            );
            let branch = branches.last_mut().unwrap();
            for _ in 0..2 {
                branch.started.step().unwrap();
                branch.playing.step_for_tests();
            }
            assert_eq!(branch.started.digest().unwrap(), unbroken.digest().unwrap());
            assert_eq!(branch.playing.digest(), unbroken.digest().unwrap());
            take(
                "13:00 on the first 1st with a move",
                save(&unbroken),
                &mut branches,
            );
        }
        if found {
            let years_end = (after.month, after.day, after.hour) == (12, 31, 13);
            let jan_eleven = (after.month, after.day, after.hour) == (1, 1, 11);
            let jan_thirteen = (after.month, after.day, after.hour) == (1, 1, 13);
            if years_end && !year_end_done[0] {
                year_end_done[0] = true;
                assert!(
                    current
                        .iter()
                        .any(|level| level.3.is_some_and(|(year, _)| year == after.year)),
                    "a level retains a switch stamp from this year"
                );
                take("31 December", save(&unbroken), &mut branches);
            } else if jan_eleven && year_end_done[0] && !year_end_done[1] {
                year_end_done[1] = true;
                take("11:00 on 1 January", save(&unbroken), &mut branches);
            } else if jan_thirteen && year_end_done[1] && !year_end_done[2] {
                year_end_done[2] = true;
                take("13:00 on 1 January", save(&unbroken), &mut branches);
            }
        }
    }
    // The branches took their saves at the named points, each one on a different tick: no branch is the unbroken game.
    let labels: Vec<_> = branches.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(
        labels,
        [
            "11:00 on the first 1st with a move",
            "13:00 on the first 1st with a move",
            "31 December",
            "11:00 on 1 January",
            "13:00 on 1 January"
        ]
    );
    // The replay moved levels in more than one year.
    assert!(moves.len() >= 5, "{moves:?}");
    let years: std::collections::BTreeSet<_> = moves.iter().map(|m| m.0.year).collect();
    assert!(years.len() >= 2, "{years:?}");
    // Monasteries do not look until the church system exists; only the farm moves.
    let buildings: std::collections::BTreeSet<_> = moves.iter().map(|m| m.1).collect();
    let place = &unbroken.state().economy.places[0];
    let farm = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    let monastery = place
        .buildings
        .iter()
        .find(|building| building.kind == "monastery")
        .unwrap();
    assert_eq!(
        buildings,
        std::collections::BTreeSet::from([farm]),
        "{moves:?}"
    );
    assert!(
        monastery
            .level_records
            .iter()
            .all(|record| record.method == 1)
    );
    // Each loaded game holds the unbroken game's levels (method and lock) at the end, as the compare each tick implies.
    for branch in &branches {
        assert_eq!(methods(branch.started.state()), methods(unbroken.state()));
        assert_eq!(methods(branch.playing.state()), methods(unbroken.state()));
    }
    // No level moved twice in a calendar month.
    let mut seen = std::collections::BTreeSet::new();
    for (date, building, level, _, _) in &moves {
        assert!(seen.insert((date.year, date.month, *building, *level)));
    }
}

/// CK-431: a simple barge ordered by the peasants at 08:00 on 31 January, built by their own three hands in the twelve hours to 20:00,
/// across the day's noon and then the payday of 1 February: saved before the noon, after it and the next morning, and each loaded
/// both ways in lockstep with the unbroken game.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One replay is saved at three named points, each loaded both ways and compared tick by tick."
)]
fn a_build_under_way_saved_and_loaded_follows_the_unbroken_game_through_noon_and_payday() {
    let rules = Arc::new(rules());
    let make = scheduler_source(&rules);
    let start = Date {
        year: 768,
        month: 1,
        day: 31,
        hour: 8,
    };
    let start_hour = GameTime::from_date(start).unwrap();
    let mut economy = fort(&rules);
    // This witness counts lost paid person-days, so its available
    // peasants hold jobs before the three build hands are chosen.
    economy.places[0].pops[0].workers = economy.places[0].pops[0]
        .employment
        .iter()
        .map(|employment| employment.workers)
        .sum();
    initialize_fort(&rules, &mut economy, start_hour);
    // Keep every available worker in the shared farm pool so the build's three hands
    // carry paid absences instead of being drawn from the unemployed.
    let place = &mut economy.places[0];
    let farm = place
        .buildings
        .iter()
        .position(|building| building.kind == "farm")
        .unwrap();
    assert_eq!(place.pops[0].workers, 8);
    let employment = ck_economy::Employment {
        sex_jobs: BTreeMap::from([(
            "peasant_labour".into(),
            ck_economy::SexCounts { men: 4, women: 4 },
        )]),
        jobs: BTreeMap::from([("peasant_labour".into(), 8)]),
        workers: 8,
        labour: BTreeMap::new(),
    };
    place.buildings[farm].employment[0] = employment.clone();
    place.pops[0].employment[farm] = employment;
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    assert_eq!(economy.places[0].pops[0].kind, "peasant");
    economy.places[0].pops[0].stock[good("hardwood")] += 8;
    economy.places[0].pops[0].stock[good("hides")] += 1;
    economy
        .order_build(&rules, 0, 0, "simple_barge", start_hour.hours())
        .unwrap();
    assert_eq!(economy.places[0].trade.jobs[0].need_goods[good("hides")], 1);
    let mut unbroken = Simulation::new(
        start_hour,
        42,
        GameState {
            economy,
            characters: ck_characters::CharacterStore::default(),
            stretches: BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        },
        make(),
        apply,
    );
    let save = |game: &Simulation<GameState, GameCommand>| {
        game.save(identity("aa").meta(42)).to_bytes().unwrap()
    };
    let end = GameTime::from_date(Date {
        year: 768,
        month: 2,
        day: 2,
        hour: 0,
    })
    .unwrap();
    let mut branches: Vec<Branch> = Vec::new();
    let (mut saw_hands, mut saw_away, mut saw_vehicle) = (false, false, false);
    while unbroken.time() < end {
        let now = unbroken.date().unwrap();
        let named = match (now.month, now.day, now.hour) {
            (1, 31, 11) => Some("11:00, before the noon"),
            (1, 31, 13) => Some("13:00, after the noon"),
            (2, 1, 9) => Some("09:00 the next morning, the build done"),
            _ => None,
        };
        if let Some(label) = named {
            let bytes = save(&unbroken);
            branches.push(Branch {
                label: label.to_owned(),
                started: started(&rules, &make, &bytes),
                playing: playing(&rules, &make, &bytes),
            });
        }
        let errors = unbroken.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let after = unbroken.date().unwrap();
        for branch in &mut branches {
            let errors = branch.started.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            branch.playing.step_for_tests();
            let digest = unbroken.digest().unwrap();
            assert_eq!(
                branch.started.digest().unwrap(),
                digest,
                "{}: a start from the save, at {after:?}",
                branch.label
            );
            assert_eq!(
                branch.playing.digest(),
                digest,
                "{}: a load during play, at {after:?}",
                branch.label
            );
        }
        let trade = &unbroken.state().economy.places[0].trade;
        saw_hands |= trade.jobs.iter().any(|job| job.hands.is_some());
        saw_away |= trade.days_away.values().sum::<u64>() == 3;
        saw_vehicle |= !trade.vehicles.is_empty();
    }
    assert!(saw_hands, "the build started");
    assert!(
        saw_away,
        "the noon counted a day away for each of its three hands"
    );
    assert!(saw_vehicle, "and it ended in a vehicle for the peasants");
    let trade = &unbroken.state().economy.places[0].trade;
    assert!(
        trade.days_away.is_empty(),
        "the payday counted the days and cleared them"
    );
    assert_eq!(trade.vehicles.len(), 1);
    assert_eq!(branches.len(), 3);
    for branch in &branches {
        assert_eq!(
            branch.started.state().economy.places[0].trade,
            *trade,
            "{}",
            branch.label
        );
    }
}

/// CK-432 (trade spec 11b.9 rule 35): an expedition of the peasants' ox-cart leaves at 08:00 on 31 January with its goods, is away at that
/// noon, waits at its destination, trades at the noon of the payday of 1 February, starts back and comes home. It is saved before the
/// first noon, after it, at the destination and after the trade, and each save is loaded both ways in lockstep with the unbroken game,
/// through the next noon and the payday.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One replay is saved at named points, each loaded both ways and compared tick by tick."
)]
fn an_expedition_under_way_saved_and_loaded_follows_the_unbroken_game_through_noon_and_payday() {
    let rules = Arc::new(rules());
    let make = scheduler_source(&rules);
    let start = Date {
        year: 768,
        month: 1,
        day: 31,
        hour: 8,
    };
    let start_hour = GameTime::from_date(start).unwrap();
    let mut economy = initialized_fort(&rules, start_hour);
    let good = |id: &str| rules.goods.iter().position(|g| g.id == id).unwrap();
    // A second place for the trip to go to, of the same make, and an ox-cart of the peasants' own.
    let mut destination = economy.places[0].clone();
    destination.id = "elsewhere".to_owned();
    destination.trade = ck_economy::PlaceTrade::default();
    for pop in &mut destination.pops {
        let fresh = ck_sim::pop_id(economy.next_pop_serial);
        economy.next_pop_serial += 1;
        let credit = economy
            .contracts
            .credit
            .get(&pop.id)
            .copied()
            .unwrap_or_else(|| ck_economy::contracts::Credit::new(500).unwrap());
        pop.id = fresh;
        economy.contracts.credit.insert(fresh, credit);
    }
    economy.places.push(destination);
    economy.trade.vehicles = 1;
    economy.places[0].trade.vehicles.push(ck_economy::Vehicle {
        number: 1,
        kind: u32::try_from(
            rules
                .vehicles
                .iter()
                .position(|v| v.id == "ox_cart")
                .unwrap(),
        )
        .unwrap(),
        pop: 0,
        free: true,
        materials: None,
    });
    economy.places[0].pops[0].stock[good("oats")] += 20;
    economy.places[0].pops[0].stock[good("barley")] += 10;
    let leg = |hours: u128| ck_economy::Leg {
        tide: None,
        mode: ck_economy::Mode::Land,
        terms: Vec::new(),
        fixed: ck_economy::Hours::new(hours.into(), 1u8.into()),
        delays: ck_economy::Delays::Along,
        key: [0; 4],
        along: Vec::new(),
        path: Vec::new(),
    };
    let goods = rules.goods.len();
    let mut plan = ck_economy::Plan {
        market_days: 1,
        back_load: None,
        planning_food: ck_economy::food_expedition::FoodRoster::default(),
        planned_food_kcal: 0,
        destination: 1,
        out: vec![leg(20)],
        back: vec![leg(5)],
        vehicles: vec![1],
        people: vec![(0, 2)],
        cargo: vec![0; goods],
        wanted: vec![0; goods],
        supplies: vec![0; goods],
        arrival: None,
    };
    plan.cargo[good("barley")] = 10;
    plan.supplies[good("oats")] = 8;
    economy
        .order_trade(&rules, 0, 0, plan, start_hour.hours())
        .unwrap();
    let gathering = crate::game::trade_panel::build(&economy, &rules, start_hour.hours());
    let pop = gathering
        .iter()
        .find(|p| p.place == economy.places[0].id && p.pop == 0)
        .unwrap();
    assert!(
        pop.jobs
            .iter()
            .any(|job| job.label == "trip to elsewhere" && job.state == "gathering")
    );
    assert_eq!(pop.vehicles.len(), 1);
    let mut building = economy.clone();
    building.places[0].pops[0].stock[good("hardwood")] = 0;
    building
        .order_build(&rules, 0, 0, "hand_cart", start_hour.hours())
        .unwrap();
    let views = crate::game::trade_panel::build(&building, &rules, start_hour.hours());
    let pop = views
        .iter()
        .find(|p| p.place == building.places[0].id && p.pop == 0)
        .unwrap();
    assert!(pop.jobs.iter().any(|job| job.label == "building hand_cart"
        && job.state == "gathering"
        && !job.lacks.is_empty()));
    let mut unbroken = Simulation::new(
        start_hour,
        42,
        GameState {
            economy,
            characters: ck_characters::CharacterStore::default(),
            stretches: BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        },
        make(),
        apply,
    );
    let save = |game: &Simulation<GameState, GameCommand>| {
        let mut meta = identity("aa").meta(42);
        meta.layers.expeditions = true;
        game.save(meta).to_bytes().unwrap()
    };
    let end = GameTime::from_date(Date {
        year: 768,
        month: 2,
        day: 2,
        hour: 0,
    })
    .unwrap();
    let mut branches: Vec<Branch> = Vec::new();
    let (mut saw_out, mut saw_waiting, mut saw_home) = (false, false, false);
    while unbroken.time() < end {
        let now = unbroken.date().unwrap();
        let named = match (now.month, now.day, now.hour) {
            (1, 31, 11) => Some("11:00 on the 31st, before the first noon"),
            (1, 31, 13) => Some("13:00 on the 31st, after the first noon"),
            (2, 1, 9) => Some("09:00 on the 1st, waiting at the destination"),
            (2, 1, 13) => Some("13:00 on the 1st, after the trade and the payday"),
            _ => None,
        };
        if let Some(label) = named {
            let bytes = save(&unbroken);
            branches.push(Branch {
                label: label.to_owned(),
                started: started(&rules, &make, &bytes),
                playing: playing(&rules, &make, &bytes),
            });
        }
        let errors = unbroken.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let after = unbroken.date().unwrap();
        for branch in &mut branches {
            let errors = branch.started.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            branch.playing.step_for_tests();
            assert!(
                branch.playing.snapshot().layers.expeditions,
                "{}",
                branch.label
            );
            let digest = unbroken.digest().unwrap();
            assert_eq!(
                branch.started.digest().unwrap(),
                digest,
                "{}: a start from the save, at {after:?}",
                branch.label
            );
            assert_eq!(
                branch.playing.digest(),
                digest,
                "{}: a load during play, at {after:?}",
                branch.label
            );
        }
        let trade = &unbroken.state().economy.places[0].trade;
        if let Some(expedition) = trade.expeditions.first() {
            let panel = crate::game::expedition_panel::build(
                &unbroken.state().economy,
                0,
                expedition,
                &rules,
                unbroken.time().hours(),
            )
            .expect("a live expedition has a panel assignment");
            assert_eq!(panel.destination, "elsewhere");
            assert_eq!(panel.people.iter().map(|group| group.count).sum::<u64>(), 2);
            assert_eq!(panel.vehicles[0].number, 1);
            assert_eq!(panel.people[0].roles.iter().map(|(_, n)| n).sum::<u64>(), 2);
            if expedition.phase == ck_economy::Phase::Waiting {
                assert_eq!(panel.remaining, 0);
            }
            let views = crate::game::trade_panel::build(
                &unbroken.state().economy,
                &rules,
                unbroken.time().hours(),
            );
            let pop = views
                .iter()
                .find(|p| p.place == panel.home && p.pop == 0)
                .unwrap();
            assert_eq!(pop.vehicles[0].expedition, Some(expedition.number));
            assert!(pop.jobs.iter().any(|job| job.label == "trip to elsewhere"));
            assert!(panel.cargo.iter().any(|good| good.id == "barley") || expedition.traded);
            saw_out |= expedition.phase == ck_economy::Phase::Outbound;
            saw_waiting |= expedition.phase == ck_economy::Phase::Waiting;
        } else if saw_waiting {
            saw_home = true;
        }
    }
    assert!(saw_out && saw_waiting, "it travelled out and waited");
    assert!(saw_home, "and came home, unloaded");
    let economy = &unbroken.state().economy;
    assert!(economy.places[0].trade.expeditions.is_empty());
    assert!(economy.places[0].trade.vehicles[0].free);
    assert_eq!(branches.len(), 4);
    for branch in &branches {
        // The saved trade state is the same; what the economy derives for display is not saved, so it is not compared.
        let loaded = &branch.started.state().economy;
        assert_eq!(loaded.trade, economy.trade, "{}", branch.label);
        for (place, expected) in loaded.places.iter().zip(&economy.places) {
            assert_eq!(place.trade, expected.trade, "{}", branch.label);
        }
    }
}

/// CK-432 (review 3): a head on offer is slaughtered at the due hour's tick, and a saved state's clock is the hour whose systems have
/// not yet run. A save made at the clock before the due hour and at the due hour itself still holds the head; one made after the
/// slaughter ran holds its result. Each loads both ways and follows the unbroken game tick by tick.
#[test]
fn a_head_on_offer_saved_either_side_of_its_due_hour_loads_both_ways() {
    let mut shipped = rules();
    shipped.held_animal_hours = 3;
    let rules = Arc::new(shipped);
    let make = scheduler_source(&rules);
    let start = Date {
        year: 768,
        month: 1,
        day: 10,
        hour: 8,
    };
    let start_hour = GameTime::from_date(start).unwrap();
    let mut economy = fort(&rules);
    let goods = rules.goods.len();
    let species = rules.herd_species.len();
    let mut origin = vec![0; species];
    origin[0] = 1;
    let mut animals = vec![0; species];
    animals[0] = 1;
    economy.trade.jobs = 1;
    economy.places[0].trade.jobs.push(ck_economy::Job {
        number: 1,
        pop: 0,
        kind: ck_economy::JobKind::Held { origin },
        made: start_hour.hours(),
        need_goods: vec![0; goods],
        need_animals: vec![0; species],
        stock: vec![0; goods],
        animals,
        fleece: BTreeMap::default(),
        conditions: ck_economy::herd_condition::Conditions::default(),
        hands: None,
        given_up: Some(start_hour.hours()),
    });
    let mut unbroken = Simulation::new(
        start_hour,
        42,
        GameState {
            economy,
            characters: ck_characters::CharacterStore::default(),
            stretches: BTreeMap::new(),
            lows: crate::game::lows::Lows::default(),
        },
        make(),
        apply,
    );
    let due = start_hour.hours() + rules.held_animal_hours;
    let mut branches: Vec<Branch> = Vec::new();
    while unbroken.time().hours() < due + 3 {
        let clock = unbroken.time().hours();
        let label = if clock == due - 1 {
            Some("the clock before the due hour")
        } else if clock == due {
            Some("the due hour's clock, its work still to run")
        } else if clock == due + 1 {
            Some("the clock after the slaughter ran")
        } else {
            None
        };
        if let Some(label) = label {
            let bytes = unbroken.save(identity("aa").meta(42)).to_bytes().unwrap();
            branches.push(Branch {
                label: label.to_owned(),
                started: started(&rules, &make, &bytes),
                playing: playing(&rules, &make, &bytes),
            });
            let on_offer = !unbroken.state().economy.places[0]
                .trade
                .jobs
                .iter()
                .all(|job| job.animals.iter().all(|head| *head == 0));
            assert_eq!(on_offer, clock <= due, "{label}");
        }
        let errors = unbroken.step().unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        for branch in &mut branches {
            let errors = branch.started.step().unwrap();
            assert!(errors.is_empty(), "{errors:?}");
            branch.playing.step_for_tests();
            let digest = unbroken.digest().unwrap();
            assert_eq!(branch.started.digest().unwrap(), digest, "{}", branch.label);
            assert_eq!(branch.playing.digest(), digest, "{}", branch.label);
        }
    }
    assert_eq!(branches.len(), 3);
}
