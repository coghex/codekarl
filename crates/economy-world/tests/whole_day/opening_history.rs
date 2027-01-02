//! Whole days: a trip that began before the start.

use super::*;
use ck_economy_opening::internal::{draw, place_outbound_histories};
use ck_economy_trade::internal::trade::start_new_job;

#[test]
fn ck477_first_payday_counts_only_live_days_for_a_placed_trip() {
    use crate::fixtures::{CLERGY, add_building};

    let mut rules = herd_rules();
    let mut state = ck_economy_consumption::fixtures::expeditions::two_places(&mut rules);
    let home = &mut state.places[0];
    let farm = add_building(&rules, home, "farm", 1);
    home.buildings[farm].method_levels[0] = 1;
    sync_levels(&rules, &mut home.buildings[farm]);
    home.buildings[farm]
        .wage_offers
        .insert("peasant_labour".into(), 6_000);
    for index in [PEASANT, CLERGY] {
        home.pops[index].workers = 2;
        home.pops[index].dependents = 0;
        let employment = Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 2)]),
            workers: 2,
            labour: BTreeMap::new(),
        };
        home.buildings[farm].employment[index] = employment.clone();
        home.pops[index].employment[farm] = employment;
    }
    for pop in &mut home.pops {
        pop.disease_state = disease::DiseaseStates::default();
    }
    prepare_test_people(home);
    let start = expeditions::hours(expeditions::at(29, 6));
    let mut plan = expeditions::the_plan(&rules, 1000, 1);
    plan.back[0] = expeditions::fixed_leg(Mode::Land, 100);
    state
        .order_trade(&rules, 0, PEASANT, plan, start - 1)
        .unwrap();
    start_new_job(&rules, &mut state, 0, start - 1).unwrap();
    let slot = u32::try_from(PEASANT).unwrap();
    let seed = (0..10_000)
        .find(|seed| draw(*seed, "home", slot, "opening-start", &[], 1000) >= 950)
        .unwrap();
    let mut report = FirstLooks {
        started: vec![(0, 1, 0)],
        ..FirstLooks::default()
    };
    place_outbound_histories(&rules, &mut state, start, seed, &mut report).unwrap();
    assert!(state.places[0].trade.days_away.is_empty());
    assert!(state.places[0].trade.worked_days_millionths.is_empty());
    for day in 29..=31 {
        run_daily_economy(&rules, &mut state, expeditions::at(day, 12)).unwrap();
    }
    let place = &state.places[0];
    let farm_id = u32::try_from(farm).unwrap();
    assert_eq!(place.trade.days_away.get(&(farm_id, slot)), Some(&6));
    assert!(
        !place
            .trade
            .days_away
            .contains_key(&(farm_id, u32::try_from(CLERGY).unwrap()))
    );
    let compare = (
        farm_id,
        u32::try_from(CLERGY).unwrap(),
        "peasant_labour".to_owned(),
    );
    assert_eq!(
        place.trade.worked_days_millionths.get(&compare),
        Some(&6_000_000)
    );
    run_closing_payday(
        &rules,
        &mut state,
        Date {
            year: 768,
            month: 4,
            day: 1,
            hour: 12,
        },
    )
    .unwrap();
    assert!(
        state.places[0].trade.days_away.is_empty(),
        "the first payday settles the live attendance"
    );
}
