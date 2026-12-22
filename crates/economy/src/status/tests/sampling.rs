//! Live and saved status snapshots and placement tests.

use super::{
    BTreeMap, Canonical, F, Profile, ProfileComponent, Reader, Snapshot, place_targets, sample,
};

#[test]
fn live_place_snapshot_saves_targets_for_a_court_without_room() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "noble".into();
    place.pops[0].culture = "ulaid".into();
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let status = place.pops[0].consumption.status.as_ref().unwrap();
    assert_eq!(status.status_pm, 0);
    assert_eq!(
        status.targets,
        [Some(F::integer(8000)), Some(F::integer(1000))]
    );
    let plan = super::herd_plan(
        &rules,
        &place,
        &crate::contracts::ContractBook::default(),
        None,
    )
    .unwrap();
    assert!(plan.reserve.is_empty());
    assert!(plan.increments.is_empty());
    let saved = place.pops[0].consumption.status.clone();
    place.pops[0].workers += 1;
    place.pops[0].consumption.luxuries_pm = 1000;
    assert_eq!(
        place.pops[0].consumption.status, saved,
        "mid-month changes do not resample"
    );
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    assert_eq!(
        place.pops[0].consumption.status.as_ref().unwrap().status_pm,
        100
    );
}

#[test]
fn court_horse_room_controls_the_opening_and_a_midmonth_switch() {
    let mut rules = crate::fixtures::shipped();
    crate::tests::flatten_pasture(&mut rules);
    let kind = rules
        .buildings
        .iter()
        .position(|b| b.id == "demesne")
        .unwrap();
    let horse_method = rules.buildings[kind]
        .methods
        .iter()
        .position(|m| m.herding.as_deref() == Some("horses"))
        .unwrap();
    let job = rules.buildings[kind].methods[horse_method]
        .producer
        .clone()
        .unwrap();
    let horses = rules
        .herd_species
        .iter()
        .position(|s| s.animal == "horses")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "noble".into();
    place.pops[0].consumption.status = Some(Snapshot {
        status_pm: 0,
        wanted_pm: 900,
        culture: "ulaid".into(),
        components: Vec::new(),
        targets: [None, Some(F::integer(10))],
    });
    let court = crate::swap_tests::add_building(&rules, &mut place, "demesne", 1);
    crate::swap_tests::own(&mut place, court, 0, 1);
    place.buildings[court].method_levels.fill(0);
    crate::tests::sync_levels(&rules, &mut place.buildings[court]);
    place.buildings[court].herds = vec![0; rules.herd_species.len()];
    place.buildings[court].employment[0].jobs.insert(job, 1);
    let locks = crate::contracts::PlaceEstateLocks::default();
    assert_eq!(
        crate::herd_wants_with_status(&rules, &place, &locks).unwrap()[court][0][horses],
        0
    );
    let saved = place.pops[0].consumption.status.clone();
    place.buildings[court].method_levels[horse_method] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[court]);
    assert!(crate::herd_wants_with_status(&rules, &place, &locks).unwrap()[court][0][horses] > 0);
    assert_eq!(place.pops[0].consumption.status, saved);
    let state = crate::fixtures::world(vec![place]);
    let mut bytes = Vec::new();
    state.encode(&mut bytes).unwrap();
    let loaded = crate::EconomyState::decode(&mut Reader::new(&bytes)).unwrap();
    assert!(
        crate::herd_wants_with_status(&rules, &loaded.places[0], &locks).unwrap()[court][0][horses]
            > 0
    );
    assert_eq!(loaded.places[0].pops[0].consumption.status, saved);
}

#[test]
fn daily_path_samples_at_the_first_and_keeps_the_snapshot_mid_month() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].kind = "noble".into();
    place.pops[0].culture = "ulaid".into();
    crate::tests::prepare_test_people(&mut place);
    let mut expected = place.clone();
    super::sample_place(
        &rules,
        &mut expected,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let sample = expected.pops[0].consumption.status.clone();
    let mut state = crate::fixtures::world(vec![place]);
    let date = |day| ck_sim::Date {
        year: 768,
        month: 3,
        day,
        hour: 12,
    };
    crate::run_daily_economy(&rules, &mut state, date(1)).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.status, sample);
    state.places[0].pops[0].consumption.luxuries_pm = 1000;
    crate::run_daily_economy(&rules, &mut state, date(2)).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.status, sample);
}

#[test]
fn untracked_pops_save_zero_and_have_no_sample() {
    let rules = crate::fixtures::shipped();
    let mut place = crate::fixtures::place(&rules, 3);
    for pop in &mut place.pops {
        pop.culture = "ulaid".into();
    }
    place.pops[2].consumption.status_pm = 99;
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    for pop in &place.pops[1..] {
        assert_eq!(pop.consumption.status_pm, 0);
        assert!(pop.consumption.status.is_none());
    }
}

#[test]
fn sampled_herds_are_shared_without_rounding() {
    let rules = crate::fixtures::herd_rules();
    let mut place = crate::fixtures::place(&rules, 2);
    for pop in &mut place.pops {
        pop.kind = "noble".into();
        pop.culture = "ulaid".into();
    }
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 2);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    let cattle = rules
        .herd_species
        .iter()
        .position(|entry| entry.animal == "cattle")
        .unwrap();
    place.buildings[farm].herds = vec![0; rules.herd_species.len()];
    place.buildings[farm].herds[cattle] = 21;
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    for pop in &place.pops {
        let sample = pop.consumption.status.as_ref().unwrap();
        let cattle = sample
            .components
            .iter()
            .find(|part| part.kind == "cattle")
            .unwrap();
        assert_eq!(cattle.held, F::ratio(21, 2));
    }
}

#[test]
fn material_rights_do_not_add_to_claimed_land() {
    let mut rules = crate::fixtures::shipped();
    let kind = rules
        .buildings
        .iter()
        .position(|item| item.id == "farm")
        .unwrap();
    rules.buildings[kind].land_per_level = 1;
    let crop = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.resource == "usable_land" && method.herding.is_none())
        .unwrap();
    let ore = rules.buildings[kind]
        .methods
        .iter()
        .position(|method| method.id == "bog_ore_digging")
        .unwrap();
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].kind = "noble".into();
    place.pops[0].culture = "ulaid".into();
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 4);
    crate::swap_tests::own(&mut place, farm, 0, 4);
    place.buildings[farm].method_levels.fill(0);
    place.buildings[farm].method_levels[crop] = 3;
    place.buildings[farm].method_levels[ore] = 1;
    crate::tests::sync_levels(&rules, &mut place.buildings[farm]);
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    let land = place.pops[0]
        .consumption
        .status
        .as_ref()
        .unwrap()
        .components
        .iter()
        .find(|component| component.kind == "land")
        .unwrap();
    assert_eq!(land.held, F::integer(3));
    let second_id = place.pops[1].id;
    place.pops[1] = place.pops[0].clone();
    place.pops[1].id = second_id;
    crate::swap_tests::own(&mut place, farm, 1, 4);
    super::sample_place(
        &rules,
        &mut place,
        &crate::contracts::ContractBook::default(),
    )
    .unwrap();
    for pop in &place.pops {
        let land = pop
            .consumption
            .status
            .as_ref()
            .unwrap()
            .components
            .iter()
            .find(|part| part.kind == "land")
            .unwrap();
        assert_eq!(land.held, F::ratio(3, 2));
    }
}

#[test]
fn monthly_target_and_exact_components_survive_a_save() {
    let profile = Profile {
        components: vec![
            ProfileComponent {
                kind: "cattle".into(),
                share: 400,
            },
            ProfileComponent {
                kind: "horses".into(),
                share: 300,
            },
            ProfileComponent {
                kind: "land".into(),
                share: 200,
            },
            ProfileComponent {
                kind: "luxuries".into(),
                share: 100,
            },
        ],
        full: BTreeMap::from([(
            "noble".into(),
            BTreeMap::from([
                ("cattle".into(), [8, 1]),
                ("horses".into(), [1, 1]),
                ("land".into(), [1, 8]),
            ]),
        )]),
        sources: Vec::new(),
    };
    let holdings = BTreeMap::from([
        ("cattle".into(), F::integer(40)),
        ("land".into(), F::integer(2)),
    ]);
    let saved = sample(&profile, "noble", "dalriatan", 20, 900, &holdings, 500)
        .unwrap()
        .unwrap();
    assert_eq!(saved.status_pm, 310);
    assert_eq!(saved.targets, [Some(F::integer(160)), Some(F::integer(20))]);
    assert_eq!(
        sample(&profile, "labourer", "dalriatan", 20, 0, &holdings, 500),
        Some(None)
    );
    let complete = BTreeMap::from([
        ("cattle".into(), F::integer(160)),
        ("horses".into(), F::integer(20)),
        ("land".into(), F::ratio(5, 2)),
    ]);
    assert_eq!(
        sample(&profile, "noble", "dalriatan", 20, 900, &complete, 1000)
            .unwrap()
            .unwrap()
            .status_pm,
        1000
    );
    let mut zero_full = profile.clone();
    zero_full
        .full
        .get_mut("noble")
        .unwrap()
        .insert("horses".into(), [0, 1]);
    let zero = sample(&zero_full, "noble", "dalriatan", 20, 900, &holdings, 500)
        .unwrap()
        .unwrap();
    assert_eq!(
        zero.components
            .iter()
            .find(|part| part.kind == "horses")
            .unwrap()
            .fill,
        F::integer(1)
    );
    let mut bytes = Vec::new();
    saved.encode(&mut bytes).unwrap();
    assert_eq!(Snapshot::decode(&mut Reader::new(&bytes)).unwrap(), saved);
}

#[test]
fn every_building_base_is_credited_before_placing() {
    let target = [Some(F::integer(20))];
    for (initial, limits) in [([12, 17], [12, 25]), ([17, 12], [25, 12])] {
        let (lines, raises) =
            place_targets(&target, &[vec![1000], vec![1000]], &initial, &limits).unwrap();
        assert_eq!(lines, initial);
        assert_eq!(raises, [vec![0], vec![0]]);
    }
    let shares = [vec![1000], vec![1000]];
    let (reserved, _) = place_targets(&target, &shares, &[0, 0], &[12, 10]).unwrap();
    assert_eq!(reserved, [12, 8]);
    let (reserved, _) = place_targets(&target, &shares, &[0, 0], &[10, 12]).unwrap();
    assert_eq!(reserved, [10, 10]);
}
