//! Opening share allocation and seeded pop disease states.

use super::*;

#[test]
fn opening_shares_round_once_per_place_then_follow_cell_order_and_caps() {
    let people = [600, 600, 600, 600];
    assert_eq!(
        opening_allocation(&people, &[500; 4], &people, 100_000).unwrap(),
        [1, 1, 0, 0]
    );
    assert_eq!(
        opening_allocation(&people, &[500; 4], &people, 200_000).unwrap(),
        [1, 0, 0, 0]
    );
    assert_eq!(
        opening_allocation(&people, &[500; 4], &[0, 600, 600, 600], 100_000).unwrap(),
        [0, 1, 1, 0]
    );
    assert!(opening_allocation(&people, &[500; 4], &people, 1_000_000).is_none());
}

#[test]
fn opening_seeds_place_totals_repeatably_and_keeps_states_exclusive() {
    let rules = crate::disease_data::Diseases::parse(include_str!(
        "../../../../../assets/game/diseases.toml"
    ))
    .unwrap();
    let cells = vec![
        OpeningCell {
            people: 600,
            stage: crate::population::Stage::Child
        };
        4
    ];
    let make = || {
        seed_opening(
            &rules.disease,
            &cells,
            &mut ck_sim::Stream::new(768, "disease.test", ck_sim::GameTime::from_hours(0)),
            true,
        )
        .unwrap()
    };
    let first = make();
    assert_eq!(first, make());
    let smallpox = first.iter().find(|row| row.id == "smallpox").unwrap();
    assert_eq!(smallpox.cells.iter().map(|c| c.immune).sum::<u64>(), 960);
    assert!((1..=2).contains(&smallpox.cells.iter().map(|c| c.infected).sum::<u64>()));
    assert!(
        smallpox
            .cells
            .iter()
            .all(|c| c.susceptible + c.infected + c.immune == 600)
    );
    let tb = first.iter().find(|row| row.id == "tuberculosis").unwrap();
    assert!(tb.cells.iter().all(|c| c.infected == 0));
}

#[test]
fn seeded_pop_states_save_plague_as_one_condition() {
    use crate::population::{Population, Sex, Stage, Stages};
    let rules = crate::disease_data::Diseases::parse(include_str!(
        "../../../../../assets/game/diseases.toml"
    ))
    .unwrap();
    let people = vec![
        Population {
            women: Stages {
                adults: 1000,
                ..Stages::default()
            },
            men: Stages {
                children: 300,
                ..Stages::default()
            },
        },
        Population {
            men: Stages {
                adults: 700,
                ..Stages::default()
            },
            ..Population::default()
        },
    ];
    let states = seed_place(
        &rules.disease,
        &people,
        &mut ck_sim::Stream::new(768, "disease.place", ck_sim::GameTime::from_hours(0)),
        false,
    )
    .unwrap();
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].diseases.len(), 7);
    let woman = crate::deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let cell = &states[0].diseases["smallpox"].cells[woman];
    assert_eq!(cell.susceptible + cell.infected + cell.immune, 1000);
    assert_eq!(states[0].plague[woman].susceptible, 1000);
    let mut bytes = Vec::new();
    states[0].encode(&mut bytes).unwrap();
    assert_eq!(
        DiseaseStates::decode(&mut Reader::new(&bytes)).unwrap(),
        states[0]
    );
}
