//! Downsize decisions, saved orders and invalidated plans.

use super::*;

#[test]
fn every_count_that_fits_is_its_own_candidate() {
    let (mut rules, state, mut land) = march();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.methods[1].size_units = 1;
    land.sea = 1;
    let place = &state.places[0];
    let prices = vec![1; rules.goods.len()];
    let jobs = BTreeMap::new();
    let look =
        look_in_year_with_test_offers(&rules, place, &land, 0, 12, Some(YEAR), &prices, &jobs)
            .unwrap();
    let made = look
        .moves
        .iter()
        .filter(|entry| entry.method == 1)
        .map(|entry| entry.plan.as_ref().unwrap().grounds.len())
        .collect::<Vec<_>>();
    // One 5-unit source and nothing free: a 1-unit target fits five times, and each count is a candidate in ascending order.
    assert_eq!(made, [1, 2, 3, 4, 5]);
}

#[test]
fn a_building_that_loses_and_could_not_do_better_plans_a_downsize() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    assert!(look_on_day(LookCadence::Winter, "place19", 0, decision_day()).unwrap());
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    assert_eq!(plan.downsize, Some(vec![0]));
    assert!(plan.sources.is_empty() && plan.grounds.is_empty());
    // The 1st applies it: the only level and all five units go, and the farm is a ruin.
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 0);
    assert!(farm.level_records.is_empty());
    assert!(farm.condition.ruins_only);
    assert!(farm.planned_move.is_none());
}

#[test]
fn a_building_that_earns_its_upkeep_keeps_its_ordinary_move() {
    let (rules, mut state, land) = winter_march(|_| {});
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    assert_eq!(plan.downsize, None);
    assert_eq!(plan.target, 2);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "One case sets the demand, the yield and the price in turn."
)]
fn an_opening_the_look_built_rescues_the_building_on_the_same_demand_snapshot() {
    let unscaled = crate::FarmlandQuality::uniform(1000);
    let (mut rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
        def.methods[0].annual_output = BTreeMap::from([("oats".into(), 1000)]);
    });
    state.places[0].buildings[0].units = 10;
    let oats = good_named(&rules, "oats");
    let forecast = (YEAR, 12);
    let snapshot = |rules: &Rules, place: &PlaceState| {
        let prices = place.month_opening_prices_milli.clone();
        let context = PlaceLookContext::new(
            rules,
            place,
            &land,
            &BTreeMap::new(),
            forecast.1,
            Some(forecast.0),
            &prices,
            None,
        )
        .unwrap();
        let standing = downsize::Standing::new(
            rules,
            place,
            &context.base,
            0,
            forecast.1,
            &context.quality,
            &prices,
        )
        .unwrap();
        (context, standing, prices)
    };
    // The demand for oats with the farm's own output left out, and what one level makes at 1,000 a year.
    let (context, standing, _) = snapshot(&rules, &state.places[0]);
    let wanted = as_rational(&standing.want_of(oats));
    let building = &state.places[0].buildings[0];
    let def = definition(&rules, building).unwrap();
    let crew = CrewFactors::of(&rules, &state.places[0].pops, building, def).unwrap();
    let made = |rules: &Rules| {
        let def = definition(rules, building).unwrap();
        let units = method_units(
            rules,
            def,
            &def.methods[0],
            Some("pasture"),
            &context.quality,
            &state.places[0].waters,
            Span::Year,
        )
        .unwrap();
        as_rational(&units[oats])
            * as_rational(&crew.good_factor(&def.methods[0], "oats", &building.level_records[0]))
    };
    let per_thousand = made(&rules);
    assert!(wanted > ExactRatio::from_integer(0.into()));
    // A level that makes two thirds of the demand: one level is all sold, two are capped at the demand.
    let target = &wanted * ExactRatio::new(2.into(), 3.into());
    let annual = (target / per_thousand * ExactRatio::from_integer(1000.into()))
        .ceil()
        .to_integer();
    let annual = u64::try_from(annual).unwrap().max(1);
    rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap()
        .methods[0]
        .annual_output = BTreeMap::from([("oats".into(), annual)]);
    rules.invalidate_derived_caches();
    let mut found = false;
    let mut price = 1_u64;
    while price < 10_u64.pow(9) && !found {
        let mut place = state.places[0].clone();
        place.month_opening_prices_milli[oats] = price;
        let (_, standing, prices) = snapshot(&rules, &place);
        if standing.loses() {
            plan_place_switches(
                &rules,
                &mut place,
                &land,
                decision_day(),
                0,
                None,
                &crate::contracts::ContractBook::default(),
            )
            .unwrap();
            let alone = standing
                .plan(&rules, &place, 0, &unscaled, &prices, &[])
                .unwrap();
            // Without the look's candidates the building would be downsized; with them it is not.
            let kept = place.buildings[0]
                .planned_move
                .as_ref()
                .is_none_or(|plan| plan.downsize.is_none());
            if alone.is_some_and(|plan| plan.downsize.is_some()) && kept {
                found = true;
            }
        }
        price += price / 8 + 1;
    }
    assert!(found, "only the look's opening rescues the building");
}

#[test]
fn the_saved_order_survives_a_reload_and_a_pause_to_the_first() {
    let (mut rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
        def.methods[3].size_units = 1;
    });
    // Six one-unit levels of one method, tagged by their last switch, and three unused units.
    let records = (0..6)
        .map(|number| level(number, 3, Some("pasture"), 13))
        .collect::<Vec<_>>();
    farm_with(&rules, &mut state, records);
    let farm = &mut state.places[0].buildings[0];
    farm.units = 9;
    for (index, record) in farm.level_records.iter_mut().enumerate() {
        record.last_switch = Some((700 + u16::try_from(index).unwrap(), 1));
    }
    let _ = &mut rules;
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let plan = place.buildings[0].planned_move.clone().expect("a plan");
    // Equal earners go highest-numbered first: the 3 unused units, then records 5 and 4.
    assert_eq!(plan.downsize, Some(vec![5, 4]));
    // Save the whole economy state that owns the plan and load it back, then pause record 0 before the 1st (the version is
    // unchanged). The 1st is then applied to the decoded state.
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    assert_eq!(
        loaded.places[0].buildings[0].planned_move.as_ref(),
        Some(&plan)
    );
    loaded.places[0].buildings[0].level_records[0].paused = true;
    apply_plans(&rules, &mut loaded, &land, on(12, YEAR), 1);
    let farm = &loaded.places[0].buildings[0];
    let tags = farm
        .level_records
        .iter()
        .map(|record| record.last_switch.unwrap().0)
        .collect::<Vec<_>>();
    // A fresh ranking would take the paused record first; the saved order removes 5 and 4 and keeps record 0.
    assert_eq!(tags, [700, 701, 702, 703]);
    assert_eq!(farm.units, 4);
    assert!(farm.planned_move.is_none());
}

#[test]
fn a_planned_downsize_is_dropped_when_the_building_is_abandoned() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert!(place.buildings[0].planned_move.is_some());
    place.buildings[0].abandoned = true;
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 5);
    assert_eq!(farm.level_records.len(), 1);
    assert!(farm.planned_move.is_none());
}

#[test]
fn a_kind_with_no_look_and_a_storehouse_never_plan_a_downsize() {
    // The monastery's look is none and the storehouse has no methods: on every day of the winter window, losing as they are,
    // neither plans anything.
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.disease_state = crate::disease::DiseaseStates::default();
    }
    let monastery = crate::swap_tests::add_building(&rules, &mut place, "monastery", 1);
    place.buildings[monastery].method_levels = vec![1];
    crate::tests::sync_levels(&rules, &mut place.buildings[monastery]);
    place.buildings[monastery].units = 5;
    let house = crate::swap_tests::storehouse(&rules, &mut place);
    place.month_opening_prices_milli = vec![1000; rules.goods.len()];
    let land = LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 10)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 10_000)]),
        fertile_cells: 10,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 10)]),
        ..Default::default()
    };
    for (month, last) in [(11, 30), (12, 31), (1, 31)] {
        for day in 1..=last {
            let date = Date {
                year: YEAR,
                month,
                day,
                hour: 12,
            };
            plan_place_switches(
                &rules,
                &mut place,
                &land,
                date,
                0,
                None,
                &crate::contracts::ContractBook::default(),
            )
            .unwrap();
            assert!(place.buildings[monastery].planned_move.is_none());
            assert!(place.buildings[house].planned_move.is_none());
        }
    }
}

#[test]
fn a_planned_downsize_is_dropped_when_the_records_changed() {
    let (rules, mut state, land) = winter_march(|rules| {
        let def = rules
            .buildings
            .iter_mut()
            .find(|def| def.id == "farm")
            .unwrap();
        for method in &mut def.methods {
            for output in method.annual_output.values_mut() {
                *output = 0;
            }
        }
    });
    let place = &mut state.places[0];
    plan_place_switches(
        &rules,
        place,
        &land,
        decision_day(),
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert!(place.buildings[0].planned_move.is_some());
    place.buildings[0].records_version += 1;
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    let farm = &state.places[0].buildings[0];
    assert_eq!(farm.units, 5);
    assert_eq!(farm.level_records.len(), 1);
    assert!(farm.planned_move.is_none());
}
