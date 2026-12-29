//! Connected supper boundary and save/reload witness.

use super::*;

/// CK-840: the saves at 11:00 and 13:00 on the 1st straddle a first-of-month noon, when seasonal production and unpaid work are updated.
/// Both are followed to 16:00: an exchange missed after the 11:00 load, or made twice after the 13:00 load, would differ there.
#[test]
fn ck622_connected_two_suppers_and_midday_reload() {
    let dir = crate::testing::Dir::new();
    let mut game = shipped_start_on_payday_morning(&dir.0, None);
    assert!(
        !game.simulation.state().economy.places.is_empty(),
        "the start has populated the economy"
    );
    let mut after_payday = None;
    let mut saves = Vec::new();
    let mut preceding = None;
    for day in 1..=3 {
        let hours: &[u8] = match day {
            1 => &[11, 12, 13, 16, 17, 18, 19],
            2 => &[12, 13, 17, 18, 19],
            _ => &[12, 13],
        };
        for &hour in hours {
            step_to(&mut game, 11, day, hour);
            let economy = &game.simulation.state().economy;
            ck_economy::validate_supper_state_at(
                game.economy_rules.as_deref().unwrap(),
                economy,
                game.simulation.time().hours(),
            )
            .unwrap();
            let eaten = economy
                .places
                .iter()
                .flat_map(|place| &place.pops)
                .map(|pop| u128::from(pop.consumption.last_food_eaten))
                .sum::<u128>();
            println!(
                "CK-622 day {day} clock {hour}:00, last meal {eaten} kcal, digest {:?}",
                game.simulation.digest().unwrap()
            );
            if hour == 18 {
                preceding = Some(economy.supper.clone());
            }
            if hour == 19 {
                assert_ne!(preceding.take().unwrap(), economy.supper);
                assert!(eaten > 0);
            }
            if (day, hour) == (1, 16) {
                after_payday = Some(game.simulation.digest().unwrap());
            }
            if day == 1 && matches!(hour, 11 | 13 | 17 | 18 | 19) {
                let path = dir.0.join("saves").join(format!("supper-{hour}.cksave"));
                let digest = save_with(&game, &path, game.simulation.state().stretches.clone());
                saves.push((hour, path, digest));
            }
        }
    }
    for (hour, path, digest) in saves {
        let mut loaded = shipped_start_on_payday_morning(&dir.0, Some(&path));
        assert_eq!(loaded.simulation.digest().unwrap(), digest);
        if matches!(hour, 11 | 13) {
            step_to(&mut loaded, 11, 1, 16);
            let digest = loaded.simulation.digest().unwrap();
            assert_eq!(Some(digest), after_payday, "saved at {hour}:00");
            if hour == 11 {
                continue;
            }
        }
        if hour == 18 {
            let mut core = test_core_running(
                shipped_start_on_payday_morning(&dir.0, Some(&path)),
                dir.0.join("saves"),
                Outputs {
                    log: Box::new(|_, _| {}),
                    publish: Box::new(|_| {}),
                    fail: Box::new(|error| panic!("{error}")),
                },
            );
            let before = core.snapshot();
            core.step_for_tests();
            let after = core.snapshot();
            assert_eq!(after.date.hour, 19);
            assert_eq!(after.economy_revision, before.economy_revision + 1);
            assert_eq!(after.history_revision, before.history_revision);
            assert_eq!(after.paused, before.paused);
            assert_ne!(after.economy, before.economy);
            crate::testing::assert_step_succeeds(&mut loaded.simulation);
            assert_eq!(
                ck_sim::Canonical::to_bytes(core.state()).unwrap(),
                ck_sim::Canonical::to_bytes(loaded.simulation.state()).unwrap()
            );
            println!(
                "CK-622 publication clock 19:00 economy revision {} -> {}, history revision {}",
                before.economy_revision, after.economy_revision, after.history_revision
            );
        }
        step_to(&mut loaded, 11, 3, 13);
        assert_eq!(
            loaded.simulation.digest().unwrap(),
            game.simulation.digest().unwrap()
        );
        assert_eq!(
            ck_sim::Canonical::to_bytes(loaded.simulation.state()).unwrap(),
            ck_sim::Canonical::to_bytes(game.simulation.state()).unwrap()
        );
    }
}

#[test]
fn ck622_failed_supper_system_leaves_entry_economy_and_named_people_unchanged() {
    let dir = crate::testing::Dir::new();
    let mut game = shipped_start_on_payday_morning(&dir.0, None);
    step_to(&mut game, 11, 1, 18);
    let when = game.simulation.time();
    let rules = game.economy_rules.as_ref().unwrap();
    let latitudes = game
        .weather
        .as_deref()
        .map_or_else(BTreeMap::new, WeatherData::latitudes);
    let entry = game.simulation.state().clone();
    let run = |state: GameState| {
        let mut scheduler = Scheduler::<GameState>::new();
        register_supper(&mut scheduler, Arc::clone(rules), latitudes.clone(), &None);
        Simulation::<GameState, GameCommand>::new(when, 42, state, scheduler, apply)
    };
    let mut invalid = entry.clone();
    let affected = &mut invalid.economy.places.last_mut().unwrap().pops[0].consumption;
    let original = affected.pantry_spoilage.clone();
    let empty_good = (0..rules.goods.len())
        .find(|&good| affected.pantry_kcal.get(good).copied().unwrap_or(0) == 0)
        .unwrap();
    let mut age_bytes = Vec::new();
    ck_sim::encode_length(1, &mut age_bytes).unwrap();
    ck_sim::Canonical::encode(&u32::try_from(empty_good).unwrap(), &mut age_bytes).unwrap();
    ck_sim::Canonical::encode(&1_u64, &mut age_bytes).unwrap();
    ck_sim::Canonical::encode(&0_u64, &mut age_bytes).unwrap();
    affected.pantry_spoilage = ck_sim::Canonical::from_bytes(&age_bytes).unwrap();
    let before = ck_sim::Canonical::to_bytes(&invalid).unwrap();
    let mut broken = run(invalid.clone());
    let errors = broken.step().unwrap();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].system, "economy.supper");
    assert_eq!(ck_sim::Canonical::to_bytes(broken.state()).unwrap(), before);
    invalid.economy.places.last_mut().unwrap().pops[0]
        .consumption
        .pantry_spoilage = original;
    let before_plans = entry
        .economy
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| (pop.id, pop.death_plans.clone()))
        .collect::<BTreeMap<_, _>>();
    let before_bodies = entry
        .characters
        .iter()
        .map(|person| (person.id, (person.life.weight, person.life.strength_units)))
        .collect::<BTreeMap<_, _>>();
    let mut repaired = run(invalid);
    let mut control = run(entry);
    assert!(repaired.step().unwrap().is_empty());
    assert!(control.step().unwrap().is_empty());
    assert_eq!(repaired.digest().unwrap(), control.digest().unwrap());
    let after_plans = control
        .state()
        .economy
        .places
        .iter()
        .flat_map(|place| &place.pops)
        .map(|pop| (pop.id, pop.death_plans.clone()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(before_plans, after_plans);
    assert!(
        control
            .state()
            .characters
            .iter()
            .any(|person| person.life.weight != before_bodies[&person.id].0)
    );
    assert!(
        control
            .state()
            .characters
            .iter()
            .all(|person| person.life.strength_units == before_bodies[&person.id].1)
    );
}
