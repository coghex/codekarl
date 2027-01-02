//! Places whose people die at a set hour, with their disease and condition rows in step (CK-635, CK-925).

use std::collections::BTreeMap;

use ck_sim::{Date, GameTime, exact_ratio::ExactRatio};

use ck_economy::{conditions, disease, fixtures};

use crate::{
    PlaceState, Rules, deaths, place_death_plan,
    population::{Memberships, Population, Sex},
};

pub fn rules() -> Rules {
    let mut rules = fixtures::herd_rules();
    rules.causes = fixtures::shipped().causes;
    rules.genetics = ck_economy::Genetics::default();
    rules
        .buildings
        .iter_mut()
        .find(|building| building.id == "farm")
        .unwrap()
        .methods
        .truncate(4);
    for row in &mut rules.causes.work_risk {
        if row.job == "peasant_labour" {
            row.death_ppm_year = [u32::MAX; 2];
            row.injury_ppm_year = [0; 2];
        }
    }
    rules
}

/// All these fixtures keep their disease and condition rows in sync with
/// the anonymous people at home, excluding named people and away workers.
pub fn place_with_people(
    rules: &Rules,
    id: &str,
    serial: u64,
    cells: Population,
    home: &Population,
) -> PlaceState {
    let mut place = fixtures::place(rules, 1);
    place.id = id.into();
    let pop = &mut place.pops[0];
    pop.id = ck_sim::pop_id(serial);
    pop.cells = cells;
    pop.workers = pop.cells.men.adults + pop.cells.women.adults;
    pop.dependents = pop.cells.men.elders + pop.cells.women.elders;
    let counts = [
        home.men.infants,
        home.women.infants,
        home.men.children,
        home.women.children,
        home.men.adults,
        home.women.adults,
        home.men.disabled,
        home.women.disabled,
        home.men.elders,
        home.women.elders,
    ];
    let members = std::array::from_fn(|cell| {
        let n = counts[cell];
        pop.disease_state.plague[cell] = disease::PlagueCell::new(n, 0, 0, 0);
        Memberships::new(n, vec![vec![n, 0, 0, 0]]).unwrap()
    });
    pop.condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: std::array::from_fn(|cell| disease::DiseaseCell::new(counts[cell], 0, 0)),
        },
    );
    place_death_plan::opening(rules, &mut place, 12).unwrap();
    place
}

pub fn elders(n: u64) -> Population {
    let mut population = Population::default();
    population.men.elders = n;
    population
}

pub fn adults(sex: Sex, n: u64) -> Population {
    let mut population = Population::default();
    match sex {
        Sex::Man => population.men.adults = n,
        Sex::Woman => population.women.adults = n,
    }
    population
}

pub fn due_death(rules: &Rules, id: &str, serial: u64) -> PlaceState {
    let mut place = place_with_people(rules, id, serial, elders(1), &elders(1));
    let mut expected = vec![ExactRatio::ZERO; rules.causes.cause.len()];
    expected[0] = ExactRatio::from(30_000_000);
    place.pops[0].death_plans.cells[8] = Some(
        deaths::DayPlan::new(
            deaths::Ledger::new(rules.causes.cause.len()),
            expected,
            &rules.causes,
        )
        .unwrap(),
    );
    place.pops[0].stock[fixtures::good(rules, "oats")] = 10;
    place
}

pub fn when(hour: u8) -> GameTime {
    GameTime::from_date(Date {
        year: 768,
        month: 3,
        day: 1,
        hour,
    })
    .unwrap()
}

pub fn inputs_for(
    places: &[PlaceState],
) -> (BTreeMap<String, Vec<Population>>, BTreeMap<String, i64>) {
    let named = places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![Population::default(); place.pops.len()],
            )
        })
        .collect();
    let temperatures = places
        .iter()
        .map(|place| (place.id.clone(), -100))
        .collect();
    (named, temperatures)
}
