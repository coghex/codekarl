//! Environmental onsets and infection pressure at home.

use super::*;

#[test]
fn daily_environmental_onsets_use_home_cells_and_saved_carries() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let male = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let elder = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Elder);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0]; 3]).unwrap());
    for index in [male, elder] {
        cells[index] = population::Memberships::new(365_000, vec![vec![365_000, 0]; 3]).unwrap();
    }
    place.pops[0].condition_states = Some(
        conditions::ConditionStates::new(
            vec!["cancer".into(), "smoke_lung".into(), "worn_joints".into()],
            cells,
        )
        .unwrap(),
    );
    let mut daily = state_of(place.clone());
    run_daily_economy(&rules, &mut daily, at(2, 12)).unwrap();
    assert_eq!(
        daily.places[0].pops[0]
            .condition_states
            .as_ref()
            .unwrap()
            .cell(male)
            .unwrap()
            .states()
            .next()
            .unwrap()[1],
        1
    );
    condition_start::apply_environmental_onsets(&rules, &mut place).unwrap();
    let states = place.pops[0].condition_states.as_ref().unwrap();
    assert_eq!(
        states
            .cell(male)
            .unwrap()
            .states()
            .map(|s| s[1])
            .collect::<Vec<_>>(),
        [1, 0, 2]
    );
    assert_eq!(
        states
            .cell(elder)
            .unwrap()
            .states()
            .map(|s| s[1])
            .collect::<Vec<_>>(),
        [9, 6, 15]
    );
    let mut bytes = Vec::new();
    states.encode(&mut bytes).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::decode(&mut Reader::new(&bytes)).unwrap());
    condition_start::apply_environmental_onsets(&rules, &mut place).unwrap();
    let states = place.pops[0].condition_states.as_ref().unwrap();
    assert_eq!(states.cell(male).unwrap().states().nth(1).unwrap()[1], 1);
    assert_eq!(states.cell(elder).unwrap().states().next().unwrap()[1], 19);
}

#[test]
fn clinical_haemochromatosis_onset_includes_disabled_and_elder_cells() {
    let rules = herd_rules();
    let mut place = place(&rules, 1);
    let mut cells =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0]]).unwrap());
    for stage in [
        population::Stage::Adult,
        population::Stage::Disabled,
        population::Stage::Elder,
    ] {
        for sex in [population::Sex::Man, population::Sex::Woman] {
            let index = deaths::DeathPlans::index(sex, stage);
            cells[index] =
                population::Memberships::new(365_000, vec![vec![0, 365_000, 0]]).unwrap();
        }
    }
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["haemochromatosis".into()], cells).unwrap());
    let mut daily = state_of(place.clone());
    run_daily_economy(&rules, &mut daily, at(2, 12)).unwrap();
    condition_start::apply_genetic_onsets(&rules, &mut place).unwrap();
    assert_eq!(
        daily.places[0].pops[0].condition_states,
        place.pops[0].condition_states
    );
    condition_start::apply_genetic_onsets(&rules, &mut place).unwrap();
    let state = place.pops[0].condition_states.as_ref().unwrap();
    for stage in [
        population::Stage::Adult,
        population::Stage::Disabled,
        population::Stage::Elder,
    ] {
        let men = deaths::DeathPlans::index(population::Sex::Man, stage);
        let women = deaths::DeathPlans::index(population::Sex::Woman, stage);
        assert_eq!(state.cell(men).unwrap().states().next().unwrap()[2], 11);
        assert_eq!(state.cell(women).unwrap().states().next().unwrap()[2], 1);
    }
}

#[test]
fn infection_snapshot_uses_anonymous_home_pressure_and_does_not_mutate() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "pneumonia");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 110;
    place.pops[0].workers = 110;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[cell] = disease::DiseaseCell::new(90, 10, 0);
    place.pops[0].disease_state.diseases.insert(
        "pneumonia".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let mut named = population::Population::default();
    named.men.adults = 10;
    let before = place.clone();
    let plan = place_disease::snapshot(
        &rules,
        &place,
        &[named.clone()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let entry = plan
        .iter()
        .find(|entry| entry.cell == cell && entry.disease == "pneumonia")
        .unwrap();
    assert_eq!(entry.flows.infections, ExactRatio::from_signed(27, 25));
    assert_eq!(
        entry.flows.recoveries,
        ExactRatio::from_signed(566_667, 1_000_000)
    );
    assert_eq!(entry.deaths, ExactRatio::from_signed(1, 10));
    assert_eq!(place, before);
    let imports = BTreeMap::from([("pneumonia".into(), ExactRatio::from(10))]);
    let imported =
        place_disease::snapshot(&rules, &place, &[named.clone()], 1, &[1000], &imports).unwrap();
    assert_eq!(
        imported
            .iter()
            .find(|entry| entry.cell == cell)
            .unwrap()
            .flows
            .infections,
        ExactRatio::from_signed(54, 25)
    );
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0]
        .disease_state
        .diseases
        .get_mut("pneumonia")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::default();
    let empty = place_disease::snapshot(&rules, &place, &[named], 1, &[1000], &imports).unwrap();
    assert_eq!(
        empty
            .iter()
            .find(|entry| entry.cell == cell)
            .unwrap()
            .flows
            .infections,
        ExactRatio::ZERO
    );
}

#[test]
fn infection_snapshot_plague_forms_share_susceptible_people() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 10;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(7, 1, 2, 0);
    let plan = place_disease::snapshot(
        &rules,
        &place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
    )
    .unwrap();
    let entries: Vec<_> = plan.iter().filter(|entry| entry.cell == cell).collect();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.disease.as_str())
            .collect::<Vec<_>>(),
        ["plague_bubonic", "plague_pneumonic"]
    );
    assert_eq!(
        entries[0].flows.infections,
        ExactRatio::from_signed(63, 1250)
    );
    assert_eq!(
        entries[1].flows.infections,
        ExactRatio::from_signed(1183, 1500)
    );
}
