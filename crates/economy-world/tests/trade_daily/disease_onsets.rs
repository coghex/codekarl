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
