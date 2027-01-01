//! Tests for job attendance.

use super::*;

#[test]
fn pooled_days_are_attributed_once_to_working_records() {
    use ck_sim::exact_ratio::ExactRatio;
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let definition = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "farm")
        .unwrap();
    let second_method = u32::try_from(definition.methods.len()).unwrap();
    definition.methods.push(definition.methods[0].clone());
    let building = &mut state.places[0].buildings[0];
    let mut extra = building.level_records[0].clone();
    extra.number = 1;
    extra.method = second_method;
    building.level_records = vec![building.level_records[0].clone(), extra].into();
    building.level_records[0].paused = false;
    building.level_records[1].paused = false;
    building.method_levels.fill(0);
    building.method_levels[0] = 1;
    building.method_levels.push(1);
    let job = definition.methods[0]
        .jobs
        .iter()
        .find(|job| !job.manager)
        .unwrap();
    let pools = level_job_pools(definition, &building.method_levels).unwrap();
    let employment = Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([(job.id.clone(), 2)]),
        workers: 2,
        labour: BTreeMap::new(),
    };
    let staffed = staffed_job_days(&pools, &employment, 30, 20).unwrap();
    let days = attributed_job_days(definition, building, &pools, &staffed, &job.id).unwrap();
    assert_eq!(days, vec![ExactRatio::from(20); 2]);
    let mut fractional = vec![0; pools.len()];
    let index = pools.iter().position(|pool| pool.job.id == job.id).unwrap();
    fractional[index] = 1;
    let days = attributed_job_days(definition, building, &pools, &fractional, &job.id).unwrap();
    assert_eq!(days, vec![ExactRatio::from_signed(1, 2); 2]);
    building.level_records[1].paused = true;
    let working = working_method_levels(building).unwrap();
    let pools = level_job_pools(definition, &working).unwrap();
    let mut staffed = vec![0; pools.len()];
    let index = pools.iter().position(|pool| pool.job.id == job.id).unwrap();
    staffed[index] = 40;
    let days = attributed_job_days(definition, building, &pools, &staffed, &job.id).unwrap();
    assert_eq!(days, vec![ExactRatio::from(40), ExactRatio::ZERO]);
}

#[test]
fn unmanaged_method_does_not_dilute_manager_coverage() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let definition = rules
        .buildings
        .iter_mut()
        .find(|kind| kind.id == "demesne")
        .unwrap();
    let mut unmanaged = definition.methods[0].clone();
    unmanaged.jobs.retain(|job| !job.manager);
    let unmanaged_index = definition.methods.len();
    definition.methods.push(unmanaged);
    let building = &mut state.places[0].buildings[1];
    let mut extra = building.level_records[0].clone();
    extra.number = 1;
    extra.method = u32::try_from(unmanaged_index).unwrap();
    building.level_records.push(extra);
    building.levels = 2;
    building.method_levels = vec![0; definition.methods.len()];
    building.method_levels[0] = 1;
    building.method_levels[unmanaged_index] = 1;
    building.employment[0].jobs.insert("steward".into(), 1);
    assert_eq!(
        manager_factor(definition, building, &[0, 0, 0], 1).unwrap(),
        1000
    );
}

#[test]
fn partially_absent_manager_uses_unrounded_person_days() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let building = &mut state.places[0].buildings[1];
    building.method_levels.fill(0);
    building.method_levels[0] = 1;
    building.employment[0].jobs.insert("steward".into(), 1);
    let definition = rules
        .buildings
        .iter()
        .find(|kind| kind.id == "demesne")
        .unwrap();
    assert_eq!(
        manager_factor(definition, building, &[10, 0, 0], 30).unwrap(),
        834
    );
}

#[test]
fn trade_hands_leave_ordinary_jobs_before_management() {
    let mut rules = shipped_rules();
    flatten_pasture(&mut rules);
    let mut state = shipped_production_fixture(&rules);
    let place = &mut state.places[0];
    place.buildings.truncate(1);
    for pop in &mut place.pops {
        pop.employment.truncate(1);
    }
    place.buildings[0].kind = "demesne".into();
    let employment = &mut place.buildings[0].employment[0];
    employment.jobs = BTreeMap::from([("steward".into(), 1), ("field_hands".into(), 2)]);
    employment.workers = 3;
    assert_eq!(trade_data::hand_buildings(&rules, place, 0, 2), [(0, 2)]);
    let employment = &mut place.buildings[0].employment[0];
    employment.jobs.remove("field_hands");
    employment.workers = 1;
    assert_eq!(trade_data::hand_buildings(&rules, place, 0, 1), [(0, 1)]);
}

#[test]
fn absence_charges_ordinary_jobs_before_managers_and_respects_bounds() {
    let rules = shipped_rules();
    let demesne = rules.buildings.iter().find(|b| b.id == "demesne").unwrap();
    let mut levels = vec![0; demesne.methods.len()];
    levels[0] = 1;
    let pools = level_job_pools(demesne, &levels).unwrap();
    let mut employment = Employment::default();
    employment.jobs.insert("steward".into(), 1);
    employment.jobs.insert("field_hands".into(), 2);
    let days = staffed_job_days(&pools, &employment, 30, 10).unwrap();
    assert_eq!((days[0], days[1]), (30, 50));
    let mut after_switch = employment.clone();
    after_switch.jobs.remove("field_hands");
    let days_after_switch = staffed_job_days(&pools, &after_switch, 30, 10).unwrap();
    assert_eq!((days_after_switch[0], days_after_switch[1]), (20, 0));
    employment.jobs.remove("steward");
    employment.jobs.insert("field_hands".into(), 1);
    let days = staffed_job_days(&pools, &employment, 30, 40).unwrap();
    assert_eq!(days[1], 0);
}

#[test]
fn employment_job_counts_round_trip() {
    let items = vec![Employment {
        sex_jobs: BTreeMap::new(),
        jobs: BTreeMap::from([("field_hands".to_owned(), 3), ("steward".to_owned(), 1)]),

        workers: 4,
        labour: BTreeMap::new(),
    }];
    let mut bytes = Vec::new();
    encode_employment(&items, &mut bytes).unwrap();
    let mut reader = Reader::new(&bytes);
    assert_eq!(decode_employment(&mut reader).unwrap(), items);
}

#[test]
fn mixed_monastery_pool_jobs_across_methods_in_manager_first_order() {
    let rules = shipped_rules();
    let monastery = rules
        .buildings
        .iter()
        .find(|b| b.id == "monastery")
        .unwrap();
    let mut levels = vec![0; monastery.methods.len()];
    levels[0] = 1;
    levels[1] = 1;
    let pools = level_job_pools(monastery, &levels).unwrap();
    assert_eq!(
        pools
            .iter()
            .map(|p| (p.job.id.as_str(), p.places))
            .collect::<Vec<_>>(),
        [("prior", 1), ("field_hands", 5), ("fishers", 6)]
    );
    let storehouse = rules
        .buildings
        .iter()
        .find(|b| b.id == "storehouse")
        .unwrap();
    assert_eq!(level_job_pools(storehouse, &[2]).unwrap()[0].places, 4);
}
