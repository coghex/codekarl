//! Disease import routes, reintroduction, and world snapshots.

use super::*;

#[test]
fn disease_imports_use_distance_sea_access_and_one_link_per_pair() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules
        .diseases
        .disease
        .retain(|row| matches!(row.id.as_str(), "smallpox" | "influenza" | "pneumonia"));
    let mut first = place(&rules, 1);
    first.id = "a".into();
    let mut state = state_of(first.clone());
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    for (id, infected) in [("b", 100), ("c", 200), ("d", 300)] {
        let mut other = first.clone();
        other.id = id.into();
        for disease in ["smallpox", "influenza", "pneumonia"] {
            let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
            cells[cell] = disease::DiseaseCell::new(0, infected, 0);
            other.pops[0].disease_state.diseases.insert(
                disease.into(),
                disease::DiseaseTrack {
                    introduction_ppm: 0,
                    cells,
                },
            );
        }
        state.places.push(other);
    }
    let neighbours = vec![
        NearbyPlace {
            id: "b".into(),
            distance_m: 30_001,
        },
        NearbyPlace {
            id: "b".into(),
            distance_m: 30_000,
        },
        NearbyPlace {
            id: "c".into(),
            distance_m: 250_000,
        },
        NearbyPlace {
            id: "d".into(),
            distance_m: 200_001,
        },
    ];
    let seas = vec![
        NearbyPlace {
            id: "b".into(),
            distance_m: 20_000,
        },
        NearbyPlace {
            id: "c".into(),
            distance_m: 200_000,
        },
        NearbyPlace {
            id: "d".into(),
            distance_m: 200_001,
        },
    ];
    let mut land: BTreeMap<_, _> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|id| {
            (
                id.to_owned(),
                LandCounts {
                    sea: 1,
                    ..LandCounts::default()
                },
            )
        })
        .collect();
    let imports = place_disease::imports(&rules, &state, "a", &neighbours, &seas, &land).unwrap();
    assert_eq!(imports["smallpox"], ExactRatio::from_signed(3, 2));
    assert_eq!(imports["influenza"], ExactRatio::from(2));
    assert_eq!(imports["pneumonia"], ExactRatio::ZERO);
    land.get_mut("a").unwrap().sea = 0;
    let inland = place_disease::imports(&rules, &state, "a", &neighbours, &seas, &land).unwrap();
    assert_eq!(inland["smallpox"], ExactRatio::from_signed(1, 2));
}

#[test]
fn seeded_reintroduction_uses_live_susceptibles_and_counts_for_introduction() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "influenza");
    let mut place = place(&rules, 1);
    place.pops[0].cells = population::Population::default();
    place.pops[0].cells.men.adults = 3;
    place.pops[0].cells.women.adults = 7;
    place.pops[0].workers = 10;
    place.pops[0].dependents = 0;
    let man = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let woman = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Adult);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[man] = disease::DiseaseCell::new(3, 0, 0);
    cells[woman] = disease::DiseaseCell::new(7, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "influenza".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let when = GameTime::from_date(at(2, 12)).unwrap();
    let name = format!("disease.reintroduction:{}:influenza", place.id);
    let seed = (0..10_000)
        .find(|seed| ck_sim::Stream::new(*seed, &name, when).below(730).unwrap() == 0)
        .unwrap();
    let mut stream = ck_sim::Stream::new(seed, &name, when);
    assert_eq!(stream.below(730).unwrap(), 0);
    let chosen = if stream.below(10).unwrap() < 3 {
        man
    } else {
        woman
    };
    let original = place.clone();
    let options = place_disease::Reintroduction {
        seed,
        when,
        sea_access: false,
    };
    let plans = place_disease::apply_with_reintroduction(
        &rules,
        &mut place,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    let track = &place.pops[0].disease_state.diseases["influenza"];
    assert_eq!(track.cells[chosen].infected, 1);
    assert_eq!(track.introduction_ppm, 200_000);
    assert!(
        plans
            .iter()
            .all(|plan| plan.deaths == ck_sim::exact_ratio::ExactRatio::ZERO)
    );
    let mut replay = original;
    place_disease::apply_with_reintroduction(
        &rules,
        &mut replay,
        &[population::Population::default()],
        1,
        &[1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(replay, place);
}

#[test]
fn plague_reintroduction_requires_sea_and_selects_the_largest_susceptible_pop() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules
        .diseases
        .disease
        .retain(|row| row.id.starts_with("plague_"));
    rules.diseases.disease[0].reintroduction_years = 1;
    let mut place = place(&rules, 2);
    let man = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    let woman = deaths::DeathPlans::index(population::Sex::Woman, population::Stage::Adult);
    for pop in &mut place.pops {
        pop.cells = population::Population::default();
        pop.workers = 0;
        pop.dependents = 0;
    }
    place.pops[0].cells.men.adults = 1;
    place.pops[0].workers = 1;
    place.pops[0].disease_state.plague[man] = disease::PlagueCell::new(1, 0, 0, 0);
    place.pops[1].cells.women.adults = 3;
    place.pops[1].workers = 3;
    place.pops[1].disease_state.plague[woman] = disease::PlagueCell::new(3, 0, 0, 0);
    let when = GameTime::from_date(at(2, 12)).unwrap();
    let name = format!("disease.reintroduction:{}:plague_bubonic", place.id);
    let seed = (0..10_000)
        .find(|seed| ck_sim::Stream::new(*seed, &name, when).below(365).unwrap() == 0)
        .unwrap();
    let named = [
        population::Population::default(),
        population::Population::default(),
    ];
    let mut inland = place.clone();
    let options = place_disease::Reintroduction {
        seed,
        when,
        sea_access: false,
    };
    place_disease::apply_with_reintroduction(
        &rules,
        &mut inland,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(inland.pops[1].disease_state.plague[woman].bubonic, 0);
    let options = place_disease::Reintroduction {
        sea_access: true,
        ..options
    };
    place_disease::apply_with_reintroduction(
        &rules,
        &mut place,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(place.pops[0].disease_state.plague[man].bubonic, 0);
    assert_eq!(place.pops[1].disease_state.plague[woman].bubonic, 1);
    assert_eq!(place.pops[1].disease_state.plague[woman].pneumonic, 0);
    assert_eq!(
        place.pops[1].disease_state.plague_introduction_ppm[0],
        666_667
    );
    inland.pops[0].cells.men.adults = 3;
    inland.pops[0].workers = 3;
    inland.pops[0].disease_state.plague[man] = disease::PlagueCell::new(3, 0, 0, 0);
    place_disease::apply_with_reintroduction(
        &rules,
        &mut inland,
        &named,
        1,
        &[1000, 1000],
        &BTreeMap::new(),
        &options,
    )
    .unwrap();
    assert_eq!(inland.pops[0].disease_state.plague[man].bubonic, 1);
    assert_eq!(inland.pops[1].disease_state.plague[woman].bubonic, 0);
}

#[test]
fn daily_disease_world_freezes_import_pressure_before_any_place_changes() {
    let mut rules = herd_rules();
    rules.diseases =
        disease_data::Diseases::parse(include_str!("../../../../assets/game/diseases.toml"))
            .unwrap();
    rules.diseases.disease.retain(|row| row.id == "influenza");
    let row = &mut rules.diseases.disease[0];
    row.reintroduction_years = 0;
    row.duration_days_milli = 1000;
    row.r0_milli = 100_000;
    row.fatal_pm = [0; 4];
    let mut a = place(&rules, 1);
    a.id = "a".into();
    let mut b = place(&rules, 1);
    b.id = "b".into();
    let cell = deaths::DeathPlans::index(population::Sex::Man, population::Stage::Adult);
    for (place, people, susceptible, infected) in [(&mut a, 1, 0, 1), (&mut b, 100, 100, 0)] {
        place.pops[0].cells = population::Population::default();
        place.pops[0].cells.men.adults = people;
        place.pops[0].workers = people;
        place.pops[0].dependents = 0;
        let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
        cells[cell] = disease::DiseaseCell::new(susceptible, infected, 0);
        place.pops[0].disease_state.diseases.insert(
            "influenza".into(),
            disease::DiseaseTrack {
                introduction_ppm: 0,
                cells,
            },
        );
    }
    let mut state = state_of(a);
    state.places.push(b);
    let named = ["a", "b"]
        .into_iter()
        .map(|id| (id.to_owned(), vec![population::Population::default()]))
        .collect();
    let crowding = ["a", "b"]
        .into_iter()
        .map(|id| (id.to_owned(), vec![1000]))
        .collect();
    let neighbours = BTreeMap::from([
        (
            "a".into(),
            vec![NearbyPlace {
                id: "b".into(),
                distance_m: 1000,
            }],
        ),
        (
            "b".into(),
            vec![NearbyPlace {
                id: "a".into(),
                distance_m: 1000,
            }],
        ),
    ]);
    let land = BTreeMap::new();
    let options = place_disease::WorldInputs {
        named: &named,
        crowding_pm: &crowding,
        neighbours: &neighbours,
        sea_neighbours: &neighbours,
        land: &land,
        seed: 42,
        when: GameTime::from_date(at(2, 12)).unwrap(),
        month: 1,
    };
    let incomplete = BTreeMap::from([("a".to_owned(), vec![1000])]);
    let invalid = place_disease::WorldInputs {
        crowding_pm: &incomplete,
        ..options
    };
    let before = state.clone();
    assert!(place_disease::apply_world(&rules, &mut state, &invalid).is_err());
    assert_eq!(state, before);
    let options = place_disease::WorldInputs {
        crowding_pm: &crowding,
        ..invalid
    };
    place_disease::apply_world(&rules, &mut state, &options).unwrap();
    assert_eq!(
        state.places[0].pops[0].disease_state.diseases["influenza"].cells[cell].infected,
        0
    );
    assert_eq!(
        state.places[1].pops[0].disease_state.diseases["influenza"].cells[cell].infected,
        3
    );
}
