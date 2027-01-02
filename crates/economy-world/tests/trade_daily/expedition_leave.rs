//! The month's leaving where workers are away on a trip (CK-486).

use super::*;
use ck_economy_consumption::fixtures::expeditions::two_places;

#[path = "../../../economy-trade/src/expedition_tests/clock.rs"]
pub(crate) mod clock;
use clock::tick;

#[test]
fn ck486_leave_carry_counts_only_workers_at_home_on_an_expedition() {
    let mut rules = herd_rules();
    let mut state = two_places(&mut rules);
    let pop = &mut state.places[0].pops[PEASANT];
    pop.workers = 20;
    pop.dependents = 0;
    pop.cells = population::Population::default();
    pop.cells.men.adults = 20;
    pop.disease_state.plague = std::array::from_fn(|_| disease::PlagueCell::default()).into();
    pop.disease_state.plague[4] = disease::PlagueCell::new(20, 0, 0, 0);
    let mut cells = std::array::from_fn(|_| disease::DiseaseCell::default());
    cells[4] = disease::DiseaseCell::new(20, 0, 0);
    pop.disease_state.diseases.insert(
        "smallpox".into(),
        disease::DiseaseTrack {
            introduction_ppm: 0,
            cells,
        },
    );
    let mut plan = the_plan(&rules, 30, 5);
    plan.people = vec![(u32::try_from(PEASANT).unwrap(), 10)];
    state
        .order_trade(&rules, 0, PEASANT, plan, hours(at(10, 5)))
        .unwrap();
    tick(&rules, &mut state, at(10, 5));
    assert_eq!(state.places[0].trade.away(PEASANT), 10);
    let named = state
        .places
        .iter()
        .map(|place| {
            (
                place.id.clone(),
                vec![population::Population::default(); place.pops.len()],
            )
        })
        .collect();
    let nearby = BTreeMap::new();
    let degree_hours = BTreeMap::new();
    place_hiring::fill_places(
        &rules,
        &mut state,
        &place_hiring::FillInputs {
            named: &named,
            nearby: &nearby,
            degree_hours: &degree_hours,
            placement: None,
        },
    )
    .unwrap();
    assert_eq!(state.places[0].pops[PEASANT].leave_carry, 500);
}
