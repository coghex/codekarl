//! Decision schedule.

use super::*;

#[test]
fn planned_move_survives_save_and_drops_if_records_were_renumbered() {
    let (rules, mut state, land) = march();
    let farm = &mut state.places[0].buildings[0];
    farm.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: farm.records_version,
        sources: vec![crate::PlannedSource {
            number: 0,
            method: 0,
            ground: Some("pasture".into()),
        }],
        target: 2,
        grounds: vec![Some("forest".into())],
        feeders: Vec::new(),
        downsize: None,
    });
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let mut reader = ck_sim::Reader::new(&bytes);
    let mut loaded = EconomyState::decode(&mut reader).unwrap();
    reader.finish().unwrap();
    assert_eq!(loaded.to_bytes().unwrap(), bytes);
    crate::rehydrate_market_prices(&rules, &mut loaded).unwrap();
    let mut changed = loaded.clone();
    let building = &mut changed.places[0].buildings[0];
    let mut replacement = building.level_records[0].clone();
    replacement.number = 1;
    building.level_records.push(replacement);
    building.level_records.remove(0);
    building.level_records[0].number = 0;
    building.records_version += 1;
    apply_plans(&rules, &mut changed, &land, on(3, YEAR), 1);
    assert_eq!(methods(&changed, 0), vec![0]);
    assert!(changed.places[0].buildings[0].planned_move.is_none());
    apply_plans(&rules, &mut loaded, &land, on(3, YEAR), 1);
    assert_eq!(methods(&loaded, 0), vec![2]);
    assert_eq!(loaded.places[0].buildings[0].records_version, 1);
    assert!(loaded.places[0].buildings[0].planned_move.is_none());
}

#[test]
fn a_decision_day_saves_a_move_until_the_next_first() {
    let (mut rules, mut state, land) = march();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.look = LookCadence::Winter;
    let place = &mut state.places[0];
    place.id = "place19".into();
    place.month_opening_prices_milli = vec![1; rules.goods.len()];
    for method in &def.methods {
        for job in &method.jobs {
            place.buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    let decision = Date {
        year: YEAR,
        month: 11,
        day: 14,
        hour: 12,
    };
    assert!(look_on_day(LookCadence::Winter, "place19", 0, decision).unwrap());
    plan_place_switches(
        &rules,
        place,
        &land,
        decision,
        0,
        None,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert_eq!(place.buildings[0].level_records[0].method, 0);
    assert!(place.buildings[0].planned_move.is_some());
    apply_plans(&rules, &mut state, &land, on(12, YEAR), 1);
    assert_eq!(methods(&state, 0), vec![2]);
    assert!(state.places[0].buildings[0].planned_move.is_none());
}

#[test]
fn joint_daily_path_plans_a_farm_move_on_its_winter_day() {
    let (mut rules, mut state, land) = march();
    let def = rules
        .buildings
        .iter_mut()
        .find(|def| def.id == "farm")
        .unwrap();
    def.look = LookCadence::Winter;
    let place = &mut state.places[0];
    place.id = "place19".into();
    place.month_opening_prices_milli = vec![1; rules.goods.len()];
    place.prices_milli = vec![1; rules.goods.len()];
    place.price_drift_carries = vec![0; rules.goods.len()];
    for method in &def.methods {
        for job in &method.jobs {
            place.buildings[0]
                .wage_offers
                .entry(job.id.clone())
                .or_insert(0);
        }
    }
    for pop in &mut place.pops {
        pop.employment.truncate(place.buildings.len());
    }
    crate::tests::prepare_test_people(place);
    let cells = place
        .pops
        .iter()
        .map(|pop| pop.cells.clone())
        .collect::<Vec<_>>();
    let states = crate::disease::seed_place(
        &rules.diseases.disease,
        &cells,
        &mut ck_sim::Stream::new(0, "disease.place", ck_sim::GameTime::from_hours(0)),
        false,
    )
    .unwrap();
    for (pop, disease) in place.pops.iter_mut().zip(states) {
        pop.disease_state = disease;
    }
    for pop in &mut place.pops {
        pop.consumption.pantry_hunger_centi = vec![0; rules.goods.len()];
        pop.consumption.ticking_carries = vec![0; rules.goods.len()];
    }
    let id = place.id.clone();
    let named = BTreeMap::from([(
        id.clone(),
        vec![crate::population::Population::default(); place.pops.len()],
    )]);
    let shelter = BTreeMap::from([(id.clone(), 0)]);
    let neighbours = BTreeMap::from([(id.clone(), Vec::new())]);
    let lands = BTreeMap::from([(id, land)]);
    let empty = BTreeMap::new();
    let date = Date {
        year: YEAR,
        month: 11,
        day: 14,
        hour: 12,
    };
    assert!(look_on_day(LookCadence::Winter, "place19", 0, date).unwrap());
    crate::run_joint_daily_economy(
        &rules,
        &mut state,
        date,
        &crate::JointDailyInputs {
            named: &named,
            quality: &empty,
            shelter: &shelter,
            recruitment: &neighbours,
            disease_neighbours: &neighbours,
            disease_sea_neighbours: &neighbours,
            land: &lands,
            trade: &neighbours,
            degree_hours: &shelter,
            seed: 0,
            latitudes: &BTreeMap::new(),
            marriage_law: false,
            grazing: crate::grazing::GrazingAccess::all_open(),
        },
    )
    .unwrap();
    assert_eq!(methods(&state, 0), vec![0]);
    assert!(
        state.places[0].buildings[0].planned_move.is_some(),
        "the joint path must perform the scheduled look"
    );
}

#[test]
fn a_planned_opening_is_dropped_when_its_free_capacity_is_taken() {
    let (rules, mut state, land) = march();
    let building = &mut state.places[0].buildings[0];
    building.units += 5;
    building.planned_move = Some(crate::PlannedMove {
        ore_claims: Vec::new(),
        records_version: building.records_version,
        sources: Vec::new(),
        target: 2,
        grounds: vec![Some("forest".into())],
        feeders: Vec::new(),
        downsize: None,
    });
    building.units -= 5;
    apply_plans(&rules, &mut state, &land, on(3, YEAR), 1);
    assert_eq!(methods(&state, 0), vec![0]);
    assert!(state.places[0].buildings[0].planned_move.is_none());
}

#[test]
fn a_switch_unlocks_next_month_and_across_december() {
    let (rules, mut state, land) = march();
    let prices = vec![1; rules.goods.len()];
    for (stamp, year, month, eligible) in [
        ((YEAR, 5), YEAR, 5, false),
        ((YEAR, 5), YEAR, 6, true),
        ((YEAR, 12), YEAR + 1, 1, true),
    ] {
        state.places[0].buildings[0].level_records[0].last_switch = Some(stamp);
        let result = look_in_year_with_test_offers(
            &rules,
            &state.places[0],
            &land,
            0,
            month,
            Some(year),
            &prices,
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(
            !result.moves.is_empty(),
            eligible,
            "{stamp:?} at {year}-{month}"
        );
    }
}
