//! Estate collection, lock ownership, and release.

use super::*;

#[test]
fn held_personal_stock_is_not_shed_when_the_pop_dies() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    place.pops[0].stock[oats] = 4;
    let mut book = ContractBook::default();
    book.capture_estate(&place, 0).unwrap();
    place.pops[0].workers = 0;
    place.pops[0].dependents = 0;
    let locks = PlaceEstateLocks::snapshot(&place, &book).unwrap();
    let mut ledger = crate::DailyConsumptionLedger::default();
    crate::shed_pop_surplus(&rules, &mut place, 0, &mut ledger, &locks).unwrap();
    assert_eq!(place.pops[0].stock[oats], 4);
}

#[test]
fn successive_estate_captures_keep_each_deceased_owners_share() {
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut place = crate::fixtures::place(&rules, 2);
    place.pops[0].id = 42;
    place.pops[1].id = 99;
    let farm = crate::swap_tests::add_building(&rules, &mut place, "farm", 1);
    crate::swap_tests::own(&mut place, farm, 0, 1);
    crate::swap_tests::own(&mut place, farm, 1, 1);
    place.buildings[farm].stock[oats] = 12;
    let mut without_contract = ContractBook::default();
    assert_eq!(without_contract.capture_estate(&place, 0), Ok(()));
    assert!(without_contract.estates.contains_key(&42));
    let mut book = ContractBook::default();
    book.insert(Contract {
        kind: "loan".into(),
        parties: [42, 99],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap();
    assert_eq!(book.capture_estate(&place, 0), Ok(()));
    assert_eq!(book.capture_estate(&place, 1), Ok(()));
    let farm = u32::try_from(farm).unwrap();
    let good = Resource::Good(u32::try_from(oats).unwrap());
    assert_eq!(book.estates[&42].owner_shares[&farm], 500);
    assert_eq!(book.estates[&99].owner_shares[&farm], 500);
    assert_eq!(book.estates[&42].buildings[&farm][&good], 6);
    assert_eq!(book.estates[&99].buildings[&farm][&good], 6);
}

#[test]
fn ck499_parallel_collapse_merges_only_its_place_estates() {
    let mut original = ContractBook::default();
    for (id, place) in [(1, "a"), (2, "b")] {
        let mut hold = EstateHold {
            pop: id,
            place: place.into(),
            ..EstateHold::default()
        };
        hold.buildings
            .entry(0)
            .or_default()
            .insert(Resource::Herd(0), 10);
        original.estates.insert(id, hold);
        original.estate_order.push(id);
    }
    let mut a = original.clone();
    let mut b = original.clone();
    *a.estates
        .get_mut(&1)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 6;
    *b.estates
        .get_mut(&2)
        .unwrap()
        .buildings
        .get_mut(&0)
        .unwrap()
        .get_mut(&Resource::Herd(0))
        .unwrap() = 7;
    let mut merged = original.clone();
    merged
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    merged
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    assert_eq!(merged.estates[&1].buildings[&0][&Resource::Herd(0)], 6);
    assert_eq!(merged.estates[&2].buildings[&0][&Resource::Herd(0)], 7);
    let saved = merged.clone();
    let mut reversed = original.clone();
    reversed
        .merge_place_estate_changes(&original, &b, "b")
        .unwrap();
    reversed
        .merge_place_estate_changes(&original, &a, "a")
        .unwrap();
    assert_eq!(reversed, saved);
    assert!(
        merged
            .merge_place_estate_changes(&original, &a, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid_book = original.clone();
    invalid_book.next_number += 1;
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid_book, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
    let mut invalid = original.clone();
    invalid.estates.get_mut(&2).unwrap().personal.insert(0, 1);
    assert!(
        merged
            .merge_place_estate_changes(&original, &invalid, "a")
            .is_err()
    );
    assert_eq!(merged, saved);
}

#[test]
fn two_unsettled_estates_dissolve_their_contract_without_credit_change() {
    let record = |a, b| Contract {
        kind: "fief".into(),
        parties: [a, b],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: Vec::new(),
    };
    let mut book = ContractBook::default();
    for pop in [1, 2, 3] {
        book.credit.insert(pop, Credit::new(500).unwrap());
    }
    book.estates.insert(
        1,
        EstateHold {
            pop: 1,
            place: "a".into(),
            ..EstateHold::default()
        },
    );
    book.estates.insert(
        2,
        EstateHold {
            pop: 2,
            place: "b".into(),
            ..EstateHold::default()
        },
    );
    book.estate_order = vec![1, 2];
    assert_eq!(book.insert(record(1, 2)), Some(1));
    assert_eq!(book.insert(record(1, 3)), Some(2));
    let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let credit = restored.credit.clone();
    let estates = restored.estates.clone();
    assert_eq!(restored.dissolve_joint_estates(), vec![1]);
    assert_eq!(restored.credit, credit);
    assert_eq!(restored.estates, estates);
    assert!(restored.records.contains_key(&2));
    assert!(restored.dissolve_joint_estates().is_empty());
}
