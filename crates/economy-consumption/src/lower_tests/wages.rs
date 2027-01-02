//! Tests for wages.

use crate::Employment;
use crate::moved_workers::{fill_local_hiring, move_open_positions_with_serial, transfer_pop};
use ck_economy::fixtures::{daily_accounting_fixture, sync_levels};
use ck_economy::internal::consumption_tests::fill_monthly_hiring;
use ck_economy::{fixtures, population};
use std::collections::BTreeMap;

#[test]
fn higher_offer_quits_then_vacated_job_hires_once() {
    let (mut rules, mut state) = daily_accounting_fixture();
    rules.hire_pm = 100;
    rules.leave_pm = 1000;
    rules
        .buildings
        .iter_mut()
        .find(|b| b.id == "farm")
        .unwrap()
        .methods[0]
        .jobs[0]
        .places = 1;
    let place = &mut state.places[0];
    let mut low = place.buildings[1].clone();
    low.wage_offers.insert("peasant_labour".into(), 5_000);
    low.employment = vec![
        Employment {
            sex_jobs: BTreeMap::new(),
            jobs: BTreeMap::from([("peasant_labour".into(), 1)]),
            workers: 1,
            labour: BTreeMap::new(),
        },
        Employment::default(),
    ];
    let mut high = low.clone();
    high.wage_offers.insert("peasant_labour".into(), 10_000);
    high.employment = vec![Employment::default(); 2];
    place.buildings = vec![low, high];
    for (index, pop) in place.pops.iter_mut().enumerate() {
        pop.workers = 1;
        pop.dependents = 0;
        pop.employment = vec![
            place.buildings[0].employment[index].clone(),
            Employment::default(),
        ];
    }
    let budgets = fill_monthly_hiring(&rules, place).unwrap();
    move_open_positions_with_serial(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        &BTreeMap::new(),
        &[budgets],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!(state.places[0].buildings[1].employment[0].workers, 1);
    assert_eq!(state.places[0].buildings[0].employment[1].workers, 1);
}

#[test]
fn claims_follow_partial_and_last_people_within_a_place() {
    let (rules, mut state) = daily_accounting_fixture();
    state.places[0].pops[0].workers = 10;
    state.places[0].buildings[1].wage_arrears.insert(0, 101);
    state.places[0].buildings[1].wage_current.insert(0, 41);
    let destination = transfer_pop(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        0,
        0,
        0,
        "labourer",
        0,
        5,
        0,
        5,
        0,
    )
    .unwrap();
    let building = &state.places[0].buildings[1];
    assert_eq!(building.wage_arrears.get(&0), Some(&51));
    assert_eq!(
        building
            .wage_arrears
            .get(&(u32::try_from(destination).unwrap())),
        Some(&50)
    );
    assert_eq!(
        building
            .wage_current
            .get(&(u32::try_from(destination).unwrap())),
        Some(&20)
    );
    transfer_pop(
        &rules,
        &mut state.places,
        &mut state.next_pop_serial,
        0,
        0,
        0,
        "labourer",
        0,
        5,
        0,
        5,
        0,
    )
    .unwrap();
    let building = &state.places[0].buildings[1];
    assert!(!building.wage_arrears.contains_key(&0));
    assert_eq!(
        building
            .wage_arrears
            .get(&(u32::try_from(destination).unwrap())),
        Some(&101)
    );
    assert_eq!(
        building
            .wage_current
            .get(&(u32::try_from(destination).unwrap())),
        Some(&41)
    );
}

#[test]
fn owners_stay_in_their_building_and_hired_workers_leave_for_low_pay() {
    use ck_economy::fixtures::PEASANT;
    use ck_economy::fixtures::add_building;
    const NOBLE: usize = 1;
    const LABOURER: usize = 2;
    let rules = fixtures::shipped();
    let mut place = fixtures::place(&rules, 3);
    place.pops[NOBLE].kind = "noble".into();
    let mut staff = |kind: &str, levels: u32, job: &str, pop: usize, workers: u64| {
        let slot = add_building(&rules, &mut place, kind, levels);
        let building = &mut place.buildings[slot];
        building.method_levels[0] = levels;
        sync_levels(&rules, building);
        assert!(building.employment[pop].add_sex_job(job, population::Sex::Man, workers));
        place.pops[pop].employment[slot] = building.employment[pop].clone();
        slot
    };
    let smithy = staff("smithy", 2, "smiths", PEASANT, 4);
    let inherited = staff("farm", 1, "peasant_labour", PEASANT, 3);
    let demesne = staff("demesne", 1, "field_hands", LABOURER, 2);
    place.buildings[inherited].heir = Some(u32::try_from(LABOURER).unwrap());
    // No building offers anything, and the peasants have hundreds of people without work.
    fill_local_hiring(&rules, &mut place).unwrap();
    let working = [smithy, inherited, demesne].map(|slot| {
        place.buildings[slot]
            .employment
            .iter()
            .map(|entry| entry.workers)
            .collect::<Vec<_>>()
    });
    assert_eq!(working, [vec![4, 0, 0], vec![0, 0, 0], vec![0, 0, 0]]);
}
