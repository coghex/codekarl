//! Security modifiers, wanted levels, violence and satisfaction.

use super::*;

#[test]
fn each_modifier_alone_and_culture_overrides() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "free_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("free_clientship", 150, None, None));

    // 1. Protection alone (+15) with untracked protector (0 strength).
    let mut state = basic_world(&rules, 2);
    state.places[0].pops[1].kind = "clergy".to_owned();
    state.places[0].pops[1].consumption.status = None;
    let lord = state.places[0].pops[1].id;
    let client = state.places[0].pops[0].id;
    state.contracts.records.insert(
        1,
        make_contract(1, "free_clientship", lord, client, date(768, 10, 1)),
    );
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let snap = state.places[0].pops[0]
        .consumption
        .security
        .as_ref()
        .unwrap();
    assert_eq!(snap.security_pm, 650);
    assert_eq!(
        snap.modifiers,
        vec![Modifier {
            source: ModifierSource::Protection {
                contract: 1,
                kind: "free_clientship".to_owned(),
                protector: lord,
            },
            amount_pm: 150,
        }]
    );

    // 2. Strength at home (+5 strictly above 1,000; 0 at exactly 1,000).
    let mut home = basic_world(&rules, 1);
    set_pop_people(&mut home.places[0].pops[0], 600, 400);
    sample_world(&rules, &mut home, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(home.places[0].pops[0].consumption.security_pm, 500);
    set_pop_people(&mut home.places[0].pops[0], 601, 400);
    sample_world(&rules, &mut home, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(home.places[0].pops[0].consumption.security_pm, 550);
    assert_eq!(
        home.places[0].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers,
        vec![Modifier {
            source: ModifierSource::HomeStrength,
            amount_pm: 50,
        }]
    );
}

#[test]
fn retinue_and_violence_modifiers_alone() {
    let rules = shipped_rules();
    // 3. Retinue (+20 for nobles from data, with superculture/subgroup/culture overrides).
    let mut retinue = basic_world(&rules, 1);
    retinue.places[0].pops[0].kind = "noble".to_owned();
    sample_world(&rules, &mut retinue, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(retinue.places[0].pops[0].consumption.security_pm, 700);
    assert_eq!(
        retinue.places[0].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers,
        vec![Modifier {
            source: ModifierSource::Retinue,
            amount_pm: 200,
        }]
    );

    let mut custom = rules.clone();
    custom
        .security_retinue
        .entry("gaelic".to_owned())
        .or_default()
        .insert("noble".to_owned(), 250);
    sample_world(&custom, &mut retinue, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(retinue.places[0].pops[0].consumption.security_pm, 750);
    custom
        .security_retinue
        .entry("connachta".to_owned())
        .or_default()
        .insert("noble".to_owned(), 0);
    sample_world(&custom, &mut retinue, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(retinue.places[0].pops[0].consumption.security_pm, 500);
    assert!(
        retinue.places[0].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers
            .is_empty()
    );

    // 4. Violence alone.
    let mut violent = basic_world(&rules, 1);
    set_pop_people(&mut violent.places[0].pops[0], 300, 200);
    violent.places[0].security.violence = ViolenceRecord::for_month(768, 10);
    for _ in 0..3 {
        assert!(violent.places[0].security.violence.record_homicide());
    }
    sample_world(&rules, &mut violent, (768, 11), &BTreeMap::new()).unwrap();
    // floor(3 * 1000 / 500) = 6 points -> -60‰ => 440‰.
    assert_eq!(violent.places[0].pops[0].consumption.security_pm, 440);
    assert_eq!(
        violent.places[0].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers,
        vec![Modifier {
            source: ModifierSource::Violence,
            amount_pm: -60,
        }]
    );
}

#[test]
fn section_five_example_and_satisfaction_baseline() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("base_clientship", 250, None, None));
    let mut state = basic_world(&rules, 2);
    // Peasant pop of 200 at a place of 600 (peasant 200 + noble 400 = 600), 1 homicide in past year.
    state.places[0].pops[0].kind = "peasant".to_owned();
    set_pop_people(&mut state.places[0].pops[0], 120, 80);
    state.places[0].pops[1].kind = "noble".to_owned();
    set_pop_people(&mut state.places[0].pops[1], 240, 160);
    state.places[0].pops[1].consumption.status = Some(status_sample(310, 900));
    state.places[0].pops[1].consumption.status_pm = 310;
    state.places[0].security = PlaceRecord::for_month(768, 10);
    assert!(state.places[0].security.violence.record_homicide());

    // Alone: 50 - floor(1 * 1000 / 600) = 49 (490‰), wanted 60 (600‰), gap 110‰ -> loses 3 satisfaction.
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let peasant = &mut state.places[0].pops[0];
    assert_eq!(peasant.consumption.security_pm, 490);
    peasant.consumption.necessities_pm = 1000;
    peasant.consumption.niceties_pm = 0;
    peasant.consumption.luxuries_pm = 0;
    let kind = rules.pop_types.iter().find(|k| k.id == "peasant").unwrap();
    let plain = satisfaction_adjusted(
        kind,
        [1000, 0, 0],
        None,
        rules.status_pts,
        None,
        rules.security_pts,
    );
    assert_eq!(satisfaction_equilibrium(&rules, peasant), Some(plain - 3));

    // Exact 10-point gap (100‰) costs 3; at or above wanted costs and gains nothing.
    let gap10 = Snapshot::from_modifiers(600, Vec::new());
    assert_eq!(
        satisfaction_adjusted(
            kind,
            [1000, 0, 0],
            None,
            rules.status_pts,
            Some(&gap10),
            rules.security_pts
        ),
        plain - 3
    );
    let at_wanted = Snapshot::from_modifiers(
        600,
        vec![Modifier {
            source: ModifierSource::Retinue,
            amount_pm: 100,
        }],
    );
    assert_eq!(
        satisfaction_adjusted(
            kind,
            [1000, 0, 0],
            None,
            rules.status_pts,
            Some(&at_wanted),
            rules.security_pts
        ),
        plain
    );

    // As base client (+25) of lord at status 31 (+3): 49 + 25 + 3 = 77 (770‰), no satisfaction cost.
    let lord_id = state.places[0].pops[1].id;
    let client_id = state.places[0].pops[0].id;
    state.contracts.records.insert(
        1,
        make_contract(1, "base_clientship", lord_id, client_id, date(768, 11, 1)),
    );
    sample_world(&rules, &mut state, (768, 12), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 770);
    assert_eq!(
        satisfaction_equilibrium(&rules, &state.places[0].pops[0]),
        Some(plain)
    );
}

#[test]
fn wanted_levels_defaults_overrides_validation_and_reload_refusal() {
    let mut rules = shipped_rules();
    assert_eq!(resolve_wanted(&rules, "connachta", "noble"), Some(600));
    assert_eq!(resolve_wanted(&rules, "connachta", "peasant"), Some(600));
    assert_eq!(resolve_wanted(&rules, "connachta", "labourer"), Some(300));
    assert_eq!(resolve_wanted(&rules, "connachta", "clergy"), Some(400));

    // Superculture -> subgroup -> culture override precedence.
    rules
        .security_wanted
        .entry("gaelic".to_owned())
        .or_default()
        .insert("peasant".to_owned(), 700);
    assert_eq!(resolve_wanted(&rules, "connachta", "peasant"), Some(700));
    rules
        .security_wanted
        .entry("connachta".to_owned())
        .or_default()
        .insert("peasant".to_owned(), 550);
    assert_eq!(resolve_wanted(&rules, "connachta", "peasant"), Some(550));
    rules.validate("economy.toml").unwrap();

    // Validation refuses unknown cultures, unknown pop types, and out-of-range values.
    let mut bad_wanted = rules.clone();
    bad_wanted
        .security_wanted
        .entry("atlantis".to_owned())
        .or_default()
        .insert("peasant".to_owned(), 500);
    assert!(bad_wanted.validate("economy.toml").is_err());

    let mut bad_level = rules.clone();
    bad_level
        .security_wanted
        .entry("gaelic".to_owned())
        .or_default()
        .insert("peasant".to_owned(), 1001);
    assert!(bad_level.validate("economy.toml").is_err());

    let mut bad_retinue = rules.clone();
    bad_retinue.pop_types[0].security_retinue_pm = 1001;
    assert!(bad_retinue.validate("economy.toml").is_err());

    let mut bad_kind = clientship_kind("bad", 0, None, None);
    assert!(bad_kind.invalid().is_some());
    bad_kind.protection = Some(Protection {
        protected_side: "stranger".to_owned(),
        amount_pm: 150,
    });
    assert!(bad_kind.invalid().is_some());

    // Reload keeps value and modifiers, and rejects tampered snapshot bytes.
    let mut state = basic_world(&rules, 1);
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let bytes = state.to_bytes().unwrap();
    let mut reloaded = EconomyState::from_bytes(&bytes).unwrap();
    crate::rehydrate_market_prices(&rules, &mut reloaded).unwrap();
    assert_eq!(
        reloaded.places[0].pops[0].consumption.security_pm,
        state.places[0].pops[0].consumption.security_pm
    );
    assert_eq!(
        reloaded.places[0].pops[0].consumption.security,
        state.places[0].pops[0].consumption.security
    );
    assert_eq!(reloaded.places[0].security, state.places[0].security);

    let mut bad_snap = Snapshot::from_modifiers(600, Vec::new());
    bad_snap.security_pm = 999; // contradicts empty modifiers (500)
    assert!(!bad_snap.valid());
    let mut bad_bytes = Vec::new();
    bad_snap.encode(&mut bad_bytes).unwrap();
    assert!(Snapshot::from_bytes(&bad_bytes).is_err());
}

#[test]
fn moving_victim_pop_away_leaves_homicide_in_source_place_and_refilled_pop_computes_security() {
    let rules = shipped_rules();
    let mut src = crate::fixtures::place(&rules, 2);
    src.id = "src".to_owned();
    src.pops[0].id = ck_sim::pop_id(1);
    src.pops[0].kind = "peasant".to_owned();
    src.pops[0].culture = "connachta".to_owned();
    set_pop_people(&mut src.pops[0], 100, 100);
    src.pops[1].id = ck_sim::pop_id(2);
    src.pops[1].kind = "peasant".to_owned();
    src.pops[1].culture = "connachta".to_owned();
    set_pop_people(&mut src.pops[1], 200, 100);
    src.security = PlaceRecord::for_month(768, 10);

    let mut dst = crate::fixtures::place(&rules, 1);
    dst.id = "dst".to_owned();
    dst.pops[0].id = ck_sim::pop_id(3);
    dst.pops[0].kind = "noble".to_owned();
    dst.pops[0].culture = "connachta".to_owned();
    set_pop_people(&mut dst.pops[0], 0, 0);
    dst.security = PlaceRecord::for_month(768, 10);
    dst.security.snapshot_people = Some(1200);

    let mut state = EconomyState {
        places: vec![src, dst],
        next_pop_serial: 4,
        ..EconomyState::default()
    };

    // Homicide occurs in src pop 0; then pop 0's person moves away to dst pop 0 (refilling it from 0!).
    let person = PersonCell {
        sex: Sex::Man,
        stage: Stage::Adult,
        childhood_mark: false,
    };
    state
        .remove_character_head_named("src", 0, person, "homicide")
        .unwrap();
    assert_eq!(state.places[0].security.violence.current, 1);

    let undo = state
        .move_character_head_named_with_rules(
            ("src", 0),
            ("dst", 0),
            person,
            &rules,
            &ck_economy_consumption::CarriedAssets,
        )
        .unwrap();
    // dst pop 0 (noble refilled from 0 at a 1200-person snapshot place) gets 500 + 50 (home) + 200 (retinue) = 750 immediately!
    assert_eq!(state.places[1].pops[0].consumption.security_pm, 750);
    assert_eq!(
        state.places[1].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .wanted_pm,
        600
    );
    // Rollback restores destination security atomically.
    state.restore_character_move(&undo);
    assert_eq!(state.places[1].pops[0].consumption.security_pm, 0);
    assert!(state.places[1].pops[0].consumption.security.is_none());

    // Move the entire victim pop away (leaving 0 people in pop 0); src's homicide count remains intact
    // and dst's homicide count stays 0.
    set_pop_people(&mut state.places[0].pops[0], 0, 0);
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].security.violence.completed_total(), Some(1));
    assert_eq!(state.places[1].security.violence.completed_total(), Some(0));
    // src has 300 remaining people and 1 homicide -> floor(1000/300) = 3 -> -30‰ => 470‰.
    assert_eq!(state.places[0].pops[1].consumption.security_pm, 470);
}
