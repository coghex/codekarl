//! The hour in which children are born.

use super::*;

fn due_delivery_fixture() -> (Rules, PlaceState, population::Population, usize) {
    use population::{Population, Sex, Stage};
    let mut rules = herd_rules();
    rules.genetics = Genetics::default();
    let mut place = place(&rules, 1);
    place.pops[0].cells = Population::default();
    place.pops[0].cells.women.adults = 2;
    place.pops[0].workers = 2;
    place.pops[0].dependents = 0;
    let cell = deaths::DeathPlans::index(Sex::Woman, Stage::Adult);
    let mut tracks = std::array::from_fn(|_| disease::DiseaseCell::default());
    tracks[cell] = disease::DiseaseCell::new(1, 0, 0);
    place.pops[0].disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells: tracks,
        },
    );
    place.pops[0].disease_state.plague[cell] = disease::PlagueCell::new(1, 0, 0, 0);
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[cell] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    place.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    let mut named = Population::default();
    named.women.adults = 1;
    place.pops[0].delivery_plan.plan_day(24_000_000);
    (rules, place, named, cell)
}

#[test]
fn a_delivery_at_negative_population_weight_uses_the_lowest_hunger_band() {
    let (rules, mut at_zero, named, _) = due_delivery_fixture();
    let mut below_zero = at_zero.clone();
    at_zero.pops[0].cell_weights.grams = 0;
    below_zero.pops[0].cell_weights.grams = -1;

    place_deliveries::hour(&rules, &mut at_zero, std::slice::from_ref(&named)).unwrap();
    place_deliveries::hour(&rules, &mut below_zero, &[named]).unwrap();
    assert_eq!(at_zero.pops[0].demography.current.births.women, 1);
    assert_eq!(below_zero.pops[0].demography, at_zero.pops[0].demography);
    assert_eq!(
        below_zero.pops[0].delivery_plan,
        at_zero.pops[0].delivery_plan
    );
    assert_eq!(below_zero.pops[0].cell_weights.grams, -1);
}

#[test]
fn hourly_deliveries_exclude_named_mothers_and_commit_live_babies() {
    use population::{Sex, Stage};
    let (rules, mut place, mut named, cell) = due_delivery_fixture();
    assert!(rules.genetics.is_empty());
    assert!(births::commit_newborn(
        &mut place.clone(),
        0,
        Sex::Woman,
        false,
        &std::collections::BTreeSet::new()
    ));
    place_deliveries::hour(&rules, &mut place, std::slice::from_ref(&named)).unwrap();
    assert_eq!(place.pops[0].cells.women.infants, 1);
    assert_eq!(place.pops[0].dependents, 1);
    assert_eq!(place.pops[0].demography.current.births.women, 1);
    assert_eq!(place.pops[0].counters.current.births, 1);
    assert_eq!(place.counters.current.births, 1);
    let infant = deaths::DeathPlans::index(Sex::Woman, Stage::Infant);
    assert_eq!(
        place.pops[0].disease_state.diseases["smallpox"].cells[infant].susceptible,
        1
    );
    let mut genetic = place.clone();
    let real_rules = herd_rules();
    genetic.pops[0].genetics = real_rules.genetics.seed_pop("ulaid").unwrap();
    let conditions = genetic.pops[0].condition_states.as_mut().unwrap();
    for id in [
        "bleeder",
        "cystic_fibrosis",
        "g6pd_deficiency",
        "haemochromatosis",
        "sickle_cell",
        "thalassaemia",
    ] {
        let counts = std::array::from_fn(|i| {
            let people = u64::from(i == cell || i == infant);
            if id == "haemochromatosis" {
                vec![people, 0, 0]
            } else {
                vec![people, 0]
            }
        });
        assert!(conditions.insert_condition(id.into(), counts));
    }
    place_deliveries::hour(&real_rules, &mut genetic, std::slice::from_ref(&named)).unwrap();
    assert_eq!(genetic.pops[0].cells.men.infants, 1);
    let before = place.clone();
    assert!(place_deliveries::hour(&rules, &mut place, &[]).is_err());
    assert_eq!(place, before);
    let mut none = before;
    named.women.adults = 2;
    none.pops[0]
        .disease_state
        .diseases
        .get_mut("smallpox")
        .unwrap()
        .cells[cell] = disease::DiseaseCell::default();
    none.pops[0].disease_state.plague[cell] = disease::PlagueCell::default();
    let mut members =
        std::array::from_fn(|_| population::Memberships::new(0, vec![vec![0, 0, 0, 0]]).unwrap());
    members[infant] = population::Memberships::new(1, vec![vec![1, 0, 0, 0]]).unwrap();
    none.pops[0].condition_states =
        Some(conditions::ConditionStates::new(vec!["pku_mark".into()], members).unwrap());
    place_deliveries::hour(&rules, &mut none, &[named]).unwrap();
    assert_eq!(none.pops[0].dependents, 1);
}
