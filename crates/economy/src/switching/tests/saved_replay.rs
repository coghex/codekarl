//! Replay across daily steps, reloads and later look days.

use super::*;

fn next_day(mut date: Date) -> Date {
    if date.day == ck_sim::days_in_month(date.year, date.month).unwrap() {
        date.day = 1;
        if date.month == 12 {
            date.month = 1;
            date.year += 1;
        } else {
            date.month += 1;
        }
    } else {
        date.day += 1;
    }
    date
}

/// The march fixture where nothing but oats is wanted, so that no move ever passes.
fn quiet() -> (Rules, EconomyState, LandCounts) {
    let (mut rules, mut state, land) = march();
    // The place burns no fuel and wants no fish, so wood and fish are worth nothing to it: the forest is tried, and no move
    // passes.
    rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 0;
    let place = &mut state.places[0];
    place.pops[0].workers = 20;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        pop.employment.truncate(1);
        pop.consumption.necessities_pm = 1000;
        pop.consumption.niceties_pm = 1000;
        pop.consumption.luxuries_pm = 1000;
    }
    (rules, state, land)
}

/// Steps the quiet fixture for some days from the first of a month of 768 by both daily entry points, with and without land, and
/// compares every day.
fn compare_the_step_with_land_to_the_plain_one(month: u8, days: u32) {
    let (rules, state, land) = quiet();
    // Wood is tried, and no move passes.
    let tried = look_with_test_offers(
        &rules,
        &state.places[0],
        &land,
        0,
        3,
        &vec![1000; rules.goods.len()],
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(!tried.moves.is_empty() && tried.answer.is_none());
    let mut state = state;
    crate::tests::prepare_test_people(&mut state.places[0]);
    let mut plain = state.clone();
    let mut switching = state;
    let lands = BTreeMap::from([("fixture".to_owned(), land)]);
    let mut date = Date {
        year: YEAR,
        month,
        day: 1,
        hour: 12,
    };
    for _ in 0..days {
        let (a, b) = (
            crate::run_daily_economy(&rules, &mut plain, date).unwrap(),
            crate::run_daily_economy_with_land(
                &rules,
                &mut switching,
                date,
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &BTreeMap::new(),
                &lands,
            )
            .unwrap(),
        );
        assert_eq!(a, b, "{date:?}");
        assert_eq!(plain, switching, "{date:?}");
        date = next_day(date);
    }
}

/// CK-676: November, with the farm's look of the winter in it, and the payday after it.
#[test]
fn where_no_move_passes_a_month_is_day_for_day_the_build_without_switching() {
    let (rules, state, _) = quiet();
    let farm = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    let november = |day| Date {
        year: YEAR,
        month: 11,
        day,
        hour: 12,
    };
    assert!(
        (1..=30).any(|day| look_on_day(farm.look, &state.places[0].id, 0, november(day)).unwrap())
    );
    compare_the_step_with_land_to_the_plain_one(11, 31);
}

#[test]
#[ignore = "year-scale: steps two years of a fixture twice; it runs only in the methods.year group, and only when the owner asks for it"]
fn where_no_move_passes_two_years_are_day_for_day_the_build_without_switching() {
    compare_the_step_with_land_to_the_plain_one(1, 2 * 365 + 1);
}

/// The march fixture made ready for the whole daily step (valid dimensions), with the place's own prices.
fn daily_march(wood_price: u64) -> (Rules, EconomyState, LandCounts) {
    let (rules, mut state, land) = march();
    let place = &mut state.places[0];
    place.pops[0].workers = 110;
    place.prices_milli = rules
        .goods
        .iter()
        .map(|good| good.base_price * 1000)
        .collect();
    place.prices_milli[good_at(&rules, "hardwood")] = wood_price;
    place.price_drift_carries = vec![0; rules.goods.len()];
    for pop in &mut place.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
        pop.employment.truncate(1);
        pop.consumption.necessities_pm = 1000;
        pop.consumption.niceties_pm = 1000;
        pop.consumption.luxuries_pm = 1000;
    }
    (rules, state, land)
}

#[test]
fn saved_month_opening_prices_drive_the_later_daily_look() {
    let (mut rules, mut state, land) = daily_march(5_000);
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .look = LookCadence::Winter;
    state.places[0].id = "place19".into();
    let wool_index = good_at(&rules, "wool");
    rules.goods[wool_index].stacked_outside = true;
    state.places[0].pops[0].stock[wool_index] = 1_000_000;
    let def = rules.buildings.iter().find(|b| b.id == "farm").unwrap();
    for method in &def.methods {
        for job in &method.jobs {
            state.places[0].buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    let oats = good_at(&rules, "oats");
    let wood = good_at(&rules, "hardwood");
    state.places[0].prices_milli[oats] = 15_000;
    let opening = state.places[0].prices_milli.clone();
    state.places[0].month_opening_prices_milli = opening.clone();
    state.places[0].prices_milli[wood] = 1;
    crate::fixtures::save_fixture_prices(&mut state);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(loaded.places[0].month_opening_prices_milli, opening);
    assert_eq!(loaded.places[0].prices_milli[wood], 1);
    let mut without_snapshot = loaded.clone();
    without_snapshot.places[0].month_opening_prices_milli[wood] = 1;
    let run = |state: &mut EconomyState, day| {
        crate::run_daily_economy_with_land(
            &rules,
            state,
            Date {
                year: YEAR,
                month: 11,
                day,
                hour: 12,
            },
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::from([("place19".to_owned(), land.clone())]),
        )
        .unwrap()
    };
    for day in 10..=14 {
        run(&mut loaded, day);
        run(&mut without_snapshot, day);
    }
    assert_eq!(loaded.places[0].month_opening_prices_milli, opening);
    assert_eq!(methods(&loaded, 0), vec![0]);
    assert!(loaded.places[0].buildings[0].planned_move.is_some());
    assert!(
        without_snapshot.places[0].buildings[0]
            .planned_move
            .is_none()
    );
}

/// Run five years through the daily decision and monthly application paths.
#[expect(
    clippy::too_many_lines,
    reason = "The replay keeps its fixture, daily loop and save checks together."
)]
fn replay() -> Vec<(u16, u8, usize, u32, u32, u32)> {
    let (mut rules, mut state, mut land, _) = culling(80);
    let shipped = level_rules();
    rules.herd_species = shipped.herd_species;
    let cattle = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "cattle")
        .unwrap();
    rules.herd_species[cattle].yields.push(HerdYield {
        good: "mutton".into(),
        units: 5,
    });
    for good in ["oats", "white_fish"] {
        let index = good_at(&rules, good);
        rules.goods[index].hunger_centi = 36_500;
    }
    rules.diet_profiles.insert(
        "peasant".into(),
        BTreeMap::from([("oats".into(), 500), ("white_fish".into(), 500)]),
    );
    rules
        .pop_types
        .iter_mut()
        .find(|p| p.id == "peasant")
        .unwrap()
        .fuel_need_milli_day = 1000;
    let def = rules.buildings.iter_mut().find(|b| b.id == "farm").unwrap();
    def.look = LookCadence::Winter;
    for (index, good) in ["oats", "white_fish", "hardwood", "peat"]
        .into_iter()
        .enumerate()
    {
        def.methods[index].annual_output = BTreeMap::from([(good.into(), 1000)]);
    }
    let mut second = state.places[0].buildings[0].clone();
    second.herds[cattle] = 60;
    let first_employment = state.places[0].buildings[0].employment.clone();
    for (index, pop) in state.places[0].pops.iter_mut().enumerate() {
        pop.employment = vec![
            first_employment[index].clone(),
            second.employment[index].clone(),
        ];
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    state.places[0].buildings.push(second);
    crate::tests::prepare_test_people(&mut state.places[0]);
    state.places[0].price_drift_carries = vec![0; rules.goods.len()];
    land.land_cells.insert("forest".into(), 12);
    land.land_cells.insert("bog".into(), 6);
    let (oats, fish, wood, peat) = (
        good_at(&rules, "oats"),
        good_at(&rules, "white_fish"),
        good_at(&rules, "hardwood"),
        good_at(&rules, "peat"),
    );
    let lands = BTreeMap::from([("fixture".to_owned(), land)]);
    let mut moves = Vec::new();
    for year in YEAR..YEAR + 5 {
        for month in 1..=12_u8 {
            let dear = [fish, wood, peat, oats, fish][usize::from(year - YEAR)];
            state.places[0].prices_milli = vec![100; rules.goods.len()];
            state.places[0].prices_milli[dear] = 400;
            for day in 1..=crate::days_in_month(year, month).unwrap() {
                let before = [methods(&state, 0), methods(&state, 1)];
                crate::run_daily_economy_with_land(
                    &rules,
                    &mut state,
                    Date {
                        year,
                        month,
                        day,
                        hour: 12,
                    },
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &BTreeMap::new(),
                    &lands,
                )
                .unwrap_or_else(|error| panic!("replay {year}-{month:02}-{day:02}: {error:?}"));
                let after = [methods(&state, 0), methods(&state, 1)];
                for building in 0..2 {
                    for (level, (was, now)) in
                        before[building].iter().zip(&after[building]).enumerate()
                    {
                        if was != now {
                            assert_eq!(day, 1, "a decision applies only on the first");
                            moves.push((
                                year,
                                month,
                                building,
                                u32::try_from(level).unwrap(),
                                *was,
                                *now,
                            ));
                        }
                    }
                }
            }
            validate_level_records(&rules, &BTreeMap::new(), &state).unwrap();
            let saved = state.to_bytes().unwrap();
            let loaded = EconomyState::from_bytes(&saved).unwrap();
            assert_eq!(loaded.to_bytes().unwrap(), saved);
        }
    }
    moves
}

#[test]
#[ignore = "year-scale: steps five years of a fixture twice; it runs only in the methods.year group, and only when the owner asks for it"]
fn a_five_year_daily_replay_has_deterministic_first_of_month_moves() {
    let first = replay();
    assert!(!first.is_empty());
    assert_eq!(first, replay());
}
