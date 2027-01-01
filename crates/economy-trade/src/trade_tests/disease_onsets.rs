//! Environmental onsets and infection pressure at home.

use super::*;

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
