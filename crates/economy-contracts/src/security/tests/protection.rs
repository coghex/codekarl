//! Protector selection, eligibility and competing clientship contracts.

use super::*;

struct SeekBelowWanted {
    local_lord: u64,
}

impl MatchPolicy for SeekBelowWanted {
    fn offers(
        &mut self,
        kind: &ContractKind,
        seeker: u64,
        today: Date,
        world: &WorldAssets<'_>,
        _book: &ContractBook,
    ) -> Result<Option<Vec<Offer>>, &'static str> {
        if kind.id != "base_clientship" {
            return Ok(None);
        }
        let pop = world
            .state
            .places
            .iter()
            .flat_map(|p| &p.pops)
            .find(|p| p.id == seeker)
            .ok_or("seeker missing")?;
        let Some(sec) = pop.consumption.security.as_ref() else {
            return Ok(None);
        };
        if sec.security_pm >= sec.wanted_pm {
            return Ok(None);
        }
        Ok(Some(vec![Offer {
            offerer: self.local_lord,
            distance_m: 0,
            order: (0, 1),
            offerer_accepts: true,
            seeker_accepts: true,
            contract: make_contract(0, &kind.id, self.local_lord, seeker, today),
        }]))
    }
}

#[test]
fn competing_protectors_ties_untracked_dead_and_status_tracking() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "free_clientship");
    rules
        .contract_kinds
        .push(clientship_kind("free_clientship", 150, None, None));
    let mut state = basic_world(&rules, 3);
    state.places[0].pops[0].kind = "peasant".to_owned();
    state.places[0].pops[1].kind = "noble".to_owned();
    state.places[0].pops[2].kind = "noble".to_owned();
    let client = state.places[0].pops[0].id;
    let lord_a = state.places[0].pops[1].id;
    let lord_b = state.places[0].pops[2].id;
    state.places[0].pops[1].consumption.status = Some(status_sample(310, 900));
    state.places[0].pops[1].consumption.status_pm = 310;
    state.places[0].pops[2].consumption.status = Some(status_sample(1000, 900));
    state.places[0].pops[2].consumption.status_pm = 1000;
    state.contracts.records.insert(
        1,
        make_contract(1, "free_clientship", lord_a, client, date(768, 9, 1)),
    );
    state.contracts.records.insert(
        2,
        make_contract(2, "free_clientship", lord_b, client, date(768, 10, 1)),
    );

    // Lord B (status 100 -> +10) beats Lord A (status 31 -> +3): total +15 + 10 = +25 => 750‰.
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let snap = state.places[0].pops[0]
        .consumption
        .security
        .as_ref()
        .unwrap();
    assert_eq!(snap.security_pm, 750);
    assert_eq!(
        snap.modifiers,
        vec![
            Modifier {
                source: ModifierSource::Protection {
                    contract: 2,
                    kind: "free_clientship".to_owned(),
                    protector: lord_b,
                },
                amount_pm: 150,
            },
            Modifier {
                source: ModifierSource::ProtectorStrength {
                    contract: 2,
                    protector: lord_b,
                    status_pm: 1000,
                },
                amount_pm: 100,
            },
        ]
    );

    // Equal totals: older contract (number 1, lord A) wins!
    state.places[0].pops[2].consumption.status = Some(status_sample(390, 900));
    state.places[0].pops[2].consumption.status_pm = 390;
    sample_world(&rules, &mut state, (768, 12), &BTreeMap::new()).unwrap();
    let snap = state.places[0].pops[0]
        .consumption
        .security
        .as_ref()
        .unwrap();
    assert_eq!(snap.security_pm, 680);
    assert_eq!(
        snap.modifiers[0].source,
        ModifierSource::Protection {
            contract: 1,
            kind: "free_clientship".to_owned(),
            protector: lord_a,
        }
    );

    // Strength bonus follows lord's status on the next snapshot (e.g. lord A rises to 80 -> +8).
    state.places[0].pops[1].consumption.status = Some(status_sample(800, 900));
    state.places[0].pops[1].consumption.status_pm = 800;
    sample_world(&rules, &mut state, (769, 1), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 730);

    // Dead protector (0 people, even before forced end runs) gives no protection.
    set_pop_people(&mut state.places[0].pops[1], 0, 0);
    set_pop_people(&mut state.places[0].pops[2], 0, 0);
    sample_world(&rules, &mut state, (769, 2), &BTreeMap::new()).unwrap();
    assert_eq!(state.places[0].pops[0].consumption.security_pm, 500);
    assert!(
        state.places[0].pops[0]
            .consumption
            .security
            .as_ref()
            .unwrap()
            .modifiers
            .is_empty()
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "The end-to-end witness sets up two places, pending range end, snapshot, and same-day rematch."
)]
#[test]
fn out_of_range_lord_gives_no_protection_and_client_matches_new_lord_same_day() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .retain(|kind| kind.id != "base_clientship");
    rules.contract_kinds.push(clientship_kind(
        "base_clientship",
        250,
        Some(5_000),
        Some(1),
    ));

    let mut home = crate::fixtures::place(&rules, 2);
    home.id = "home".to_owned();
    home.pops[0].id = ck_sim::pop_id(1);
    home.pops[0].kind = "peasant".to_owned();
    home.pops[0].culture = "connachta".to_owned();
    set_pop_people(&mut home.pops[0], 120, 80);
    home.pops[1].id = ck_sim::pop_id(2);
    home.pops[1].kind = "noble".to_owned();
    home.pops[1].culture = "connachta".to_owned();
    set_pop_people(&mut home.pops[1], 12, 8);
    home.pops[1].consumption.status = Some(status_sample(600, 900));
    home.pops[1].consumption.status_pm = 600;

    let mut far = crate::fixtures::place(&rules, 1);
    far.id = "far".to_owned();
    far.pops[0].id = ck_sim::pop_id(3);
    far.pops[0].kind = "noble".to_owned();
    far.pops[0].culture = "connachta".to_owned();
    set_pop_people(&mut far.pops[0], 12, 8);
    far.pops[0].consumption.status = Some(status_sample(500, 900));
    far.pops[0].consumption.status_pm = 500;

    let client = home.pops[0].id;
    let local_lord = home.pops[1].id;
    let far_lord = far.pops[0].id;

    let mut contracts = ContractBook::default();
    for id in [client, local_lord, far_lord] {
        contracts.credit.insert(id, Credit::new(500).unwrap());
    }
    let first = contracts
        .insert(make_contract(
            0,
            "base_clientship",
            far_lord,
            client,
            date(768, 9, 1),
        ))
        .unwrap();
    assert_eq!(first, 1);
    // Far lord moved out of range in the previous month, leaving a pending range check.
    let locations = BTreeMap::from([
        (client, "home".to_owned()),
        (local_lord, "home".to_owned()),
        (far_lord, "far".to_owned()),
    ]);
    contracts
        .note_movement(far_lord, far_lord + 99, "far", &locations)
        .unwrap();

    let nearby = BTreeMap::from([
        (
            "home".to_owned(),
            vec![NearbyPlace {
                id: "far".to_owned(),
                distance_m: 10_000,
            }],
        ),
        (
            "far".to_owned(),
            vec![NearbyPlace {
                id: "home".to_owned(),
                distance_m: 10_000,
            }],
        ),
    ]);
    let mut state = EconomyState {
        places: vec![home, far],
        next_pop_serial: 4,
        contracts,
        ..EconomyState::default()
    };

    // 1st snapshot: pending forced end means far lord gives NO protection -> security drops to 500 < 600.
    let today = date(768, 11, 1);
    sample_world(&rules, &mut state, (today.year, today.month), &nearby).unwrap();
    let snap = state.places[0].pops[0]
        .consumption
        .security
        .as_ref()
        .unwrap();
    assert_eq!(snap.security_pm, 500);
    assert!(snap.security_pm < snap.wanted_pm);

    // Same day's contract stage: forced end runs first, then client seeks and matches local_lord.
    let now = GameTime::from_date(today).unwrap().hours();
    let mut book = state.contracts.clone();
    let mut world = WorldAssets::new(&rules, &state, &book, now).unwrap();
    settle_pending_in_world(
        &mut world,
        &mut book,
        today,
        &rules.contract_kinds,
        &nearby,
        10,
        12,
    )
    .unwrap();
    assert!(
        !book.records.contains_key(&1),
        "forced end cleared the out-of-range contract first"
    );

    let mut policy = SeekBelowWanted { local_lord };
    match_in_world(
        &mut world,
        &mut book,
        today,
        &rules.contract_kinds,
        &mut policy,
    )
    .unwrap();
    assert_eq!(book.records.len(), 1);
    let new_contract = book.records.values().next().unwrap();
    assert_eq!(new_contract.parties, [local_lord, client]);
}

#[test]
fn merged_client_newer_contract_pending_forced_end_gives_no_protection() {
    let mut rules = shipped_rules();
    rules
        .contract_kinds
        .push(clientship_kind("free_clientship", 150, None, Some(1)));
    let mut state = basic_world(&rules, 3);
    state.places[0].pops[0].kind = "peasant".to_owned();
    state.places[0].pops[1].kind = "noble".to_owned();
    state.places[0].pops[2].kind = "noble".to_owned();
    let client = state.places[0].pops[0].id;
    let older_lord = state.places[0].pops[1].id;
    let newer_lord = state.places[0].pops[2].id;
    // Newer lord has higher status (100 -> +10), older lord has lower status (31 -> +3).
    state.places[0].pops[1].consumption.status = Some(status_sample(310, 900));
    state.places[0].pops[1].consumption.status_pm = 310;
    state.places[0].pops[2].consumption.status = Some(status_sample(1000, 900));
    state.places[0].pops[2].consumption.status_pm = 1000;
    // Use a real merge_full from a merging pop holding contract 2 onto client holding contract 1!
    let merged_source = ck_sim::pop_id(99);
    state
        .contracts
        .credit
        .insert(merged_source, Credit::new(500).unwrap());
    let first = state
        .contracts
        .insert(make_contract(
            0,
            "free_clientship",
            older_lord,
            client,
            date(768, 9, 1),
        ))
        .unwrap();
    let second = state
        .contracts
        .insert(make_contract(
            0,
            "free_clientship",
            newer_lord,
            merged_source,
            date(768, 10, 1),
        ))
        .unwrap();
    assert_eq!((first, second), (1, 2));
    state
        .contracts
        .merge_full(merged_source, client, 50, 200)
        .unwrap();

    // Contract 2 is pending its forced end from the merge limit (1), so only contract 1 counts!
    sample_world(&rules, &mut state, (768, 11), &BTreeMap::new()).unwrap();
    let snap = state.places[0].pops[0]
        .consumption
        .security
        .as_ref()
        .unwrap();
    assert_eq!(snap.security_pm, 680);
    assert_eq!(
        snap.modifiers[0].source,
        ModifierSource::Protection {
            contract: 1,
            kind: "free_clientship".to_owned(),
            protector: older_lord,
        }
    );
}
