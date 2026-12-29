//! Opening contracts in the shipped Ireland scenario.

use super::*;

pub(super) fn shipped_scenario() -> ScenarioEconomy {
    let assets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    ScenarioEconomy::load(assets.join("scenarios/ireland-768/economy.toml")).unwrap()
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "Verifies all four opening Ireland-768 contracts, Armagh carry replay and refusal paths."
)]
fn opening_ireland_768_contracts_armagh_carry_and_missing_party_refusal() {
    let rules = fixtures::shipped();
    let scenario = shipped_scenario();
    assert_eq!(scenario.opening_contracts.len(), 4);

    let land = crate::LandCounts {
        land_cells: BTreeMap::from([("pasture".into(), 100), ("forest".into(), 100)]),
        fertility_pm: BTreeMap::from([("pasture".into(), 100_000), ("forest".into(), 100_000)]),
        fertile_cells: 200,
        fertile_cells_by_terrain: BTreeMap::from([("pasture".into(), 100), ("forest".into(), 100)]),
        ..crate::LandCounts::default()
    };
    let mut test_scenario = scenario.clone();
    test_scenario.horses_always.clear();
    test_scenario.stone_built.clear(); // This fixture supplies only its four contract locations.
    let locations = vec![
        StartLocation {
            id: "cashel".into(),
            kind: "cashel".into(),
            size: 3,
            latitude_e4: 530_000,
            land: land.clone(),
        },
        StartLocation {
            id: "ailech".into(),
            kind: "cashel".into(),
            size: 3,
            latitude_e4: 530_000,
            land: land.clone(),
        },
        StartLocation {
            id: "clonmacnoise".into(),
            kind: "monastery".into(),
            size: 4,
            latitude_e4: 530_000,
            land: land.clone(),
        },
        StartLocation {
            id: "armagh".into(),
            kind: "monastery".into(),
            size: 4,
            latitude_e4: 530_000,
            land: land.clone(),
        },
    ];
    let start = Date {
        year: 768,
        month: 10,
        day: 9,
        hour: 0,
    };
    let (mut state, _) =
        crate::starting_state_at(&rules, &test_scenario, &locations, start).unwrap();
    // The four named contracts, then one for the other household at Clonmacnoise and for Armagh's (CK-708).
    assert_eq!(state.contracts.records.len(), 6);
    for record in state.contracts.records.values() {
        let client = record.parties[1];
        assert_eq!(
            state
                .contracts
                .for_pop(client)
                .filter(|other| other.kind != "loan")
                .count(),
            1,
            "one clientship for a household"
        );
    }

    let by_place = |place_id: &str| {
        let place = state.places.iter().find(|p| p.id == place_id).unwrap();
        let pop_ids: Vec<u64> = place.pops.iter().map(|p| p.id).collect();
        state
            .contracts
            .records
            .values()
            .find(|c| pop_ids.contains(&c.parties[0]) && pop_ids.contains(&c.parties[1]))
            .unwrap()
            .clone()
    };

    let cashel = by_place("cashel");
    assert_eq!(cashel.kind, "base_clientship");
    // 765-03-01 -> first due 765-04-01 through 768-10-01 = 43 periods paid.
    assert_eq!(cashel.schedule.periods_paid(), 43);
    assert_eq!(cashel.schedule.next_due_date(), Some(date(768, 11, 1)));
    assert!(
        cashel.directions[1]
            .term
            .values()
            .all(|item| item.arrears == 0)
    );

    let ailech = by_place("ailech");
    assert_eq!(ailech.kind, "free_clientship");
    assert_eq!(ailech.schedule.periods_paid(), 31);
    assert_eq!(ailech.schedule.next_due_date(), Some(date(768, 11, 1)));
    assert!(
        ailech.directions[1]
            .term
            .values()
            .all(|item| item.arrears == 0)
    );

    let clon = by_place("clonmacnoise");
    assert_eq!(clon.kind, "base_clientship");
    assert_eq!(clon.schedule.periods_paid(), 55);
    assert_eq!(clon.schedule.next_due_date(), Some(date(768, 11, 1)));
    assert!(
        clon.directions[1]
            .term
            .values()
            .all(|item| item.arrears == 0)
    );

    // Armagh loan: 40 bushels of oats at 1% (0.4/month), 6 periods paid (May..Oct 768), carry = 0.4.
    let armagh = by_place("armagh");
    assert_eq!(armagh.kind, "loan");
    assert_eq!(armagh.schedule.periods_paid(), 6);
    assert_eq!(armagh.schedule.next_due_date(), Some(date(768, 11, 1)));
    let oats = good_index(&rules, "oats");
    let oats_res = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(
        armagh.directions[0].principal[&oats_res].millionths,
        40_000_000
    );
    assert_eq!(armagh.directions[0].term[&oats_res].arrears, 0);
    assert_eq!(
        armagh.directions[0].term[&oats_res]
            .carry
            .remainder_billionths(),
        400_000_000
    );

    // Ensure Armagh peasant has oats; run 1 Nov (carry -> 0.8, 0 paid) and 1 Dec (carry -> 0.2, 1 oat paid)!
    let armagh_place = state.places.iter_mut().find(|p| p.id == "armagh").unwrap();
    let client_slot = armagh_place
        .pops
        .iter()
        .position(|p| p.id == armagh.parties[1])
        .unwrap();
    let lord_slot = armagh_place
        .pops
        .iter()
        .position(|p| p.id == armagh.parties[0])
        .unwrap();
    armagh_place.pops[client_slot].stock[oats] = 100;
    // The same household owes the lord a clientship's dues too. It has their goods, so that it pays none of them in oats.
    let client = &mut armagh_place.pops[client_slot];
    for due in state.contracts.records.values() {
        if due.kind == "loan" || due.parties[1] != client.id {
            continue;
        }
        for item in due.directions[1].term.iter() {
            if let Resource::Good(good) = item.resource {
                let units = u64::try_from(item.value.base_millionths / 1_000_000).unwrap();
                client.stock[good as usize] = units * 3;
            }
        }
    }
    // What the lord's home has no room for after November's other dues goes to the lord's own monastery.
    let lord_holds = |place: &PlaceState| {
        let own = &place.buildings[0];
        let (owners, _) = crate::owner_shares_readonly(place, 0).unwrap();
        assert_eq!((own.kind.as_str(), owners[lord_slot]), ("monastery", 1000));
        place.pops[lord_slot].stock[oats] + own.stock[oats]
    };
    let lord_oats_before = lord_holds(armagh_place);

    contracts::run_due_and_close_stage(&rules, &mut state, date(768, 11, 1), &BTreeMap::new())
        .unwrap();
    let after_nov = state.contracts.records[&armagh.number].clone();
    assert_eq!(
        after_nov.directions[0].term[&oats_res]
            .carry
            .remainder_billionths(),
        800_000_000
    );
    let armagh_place = state.places.iter().find(|p| p.id == "armagh").unwrap();
    assert_eq!(
        lord_holds(armagh_place),
        lord_oats_before,
        "nothing paid on 1 November"
    );

    contracts::run_due_and_close_stage(&rules, &mut state, date(768, 12, 1), &BTreeMap::new())
        .unwrap();
    let after_dec = state.contracts.records[&armagh.number].clone();
    assert_eq!(
        after_dec.directions[0].term[&oats_res]
            .carry
            .remainder_billionths(),
        200_000_000
    );
    let armagh_place = state.places.iter().find(|p| p.id == "armagh").unwrap();
    assert_eq!(
        lord_holds(armagh_place),
        lord_oats_before + 1,
        "1 oat paid on 1 December"
    );

    // Missing lord or missing client refuses load, naming it!
    let mut bad_lord = test_scenario.clone();
    bad_lord.opening_contracts = vec![OpeningContract {
        place: "clonmacnoise".into(),
        kind: "base_clientship".into(),
        lord: "noble".into(), // clonmacnoise has no noble house!
        client: "peasant".into(),
        made: "764-03-01".into(),
        good: None,
        amount: None,
    }];
    let err: DataError =
        crate::starting_state_at(&rules, &bad_lord, &locations, start).unwrap_err();
    assert!(
        err.problem.contains("noble") && err.problem.contains("clonmacnoise"),
        "error names missing lord and place: {err}"
    );
}
