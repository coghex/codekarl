//! Saved contract records, bundle order, and party rebinding.

use super::*;

#[test]
fn economy_save_preserves_the_shared_contract_book_and_credit() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    place.pops[0].id = 42;
    let mut state = crate::fixtures::world(vec![place]);
    state.contracts.credit.insert(42, Credit::new(614).unwrap());
    let restored = crate::EconomyState::from_bytes(&state.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.contracts.credit[&42].value(), 614);
    assert_eq!(restored.contracts, state.contracts);
}

#[test]
fn due_payment_is_once_across_reload_and_the_final_period_ends() {
    let mut schedule = Schedule::new(date(768, 11, 9), Period::Monthly, Some(2)).unwrap();
    assert_eq!(schedule.take_due(date(768, 12, 1)).unwrap(), None);
    schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
    assert_eq!(schedule.take_due(date(769, 1, 1)).unwrap(), Some(false));
    schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
    assert_eq!(schedule.take_due(date(769, 1, 1)).unwrap(), None);
    assert_eq!(schedule.take_due(date(769, 2, 1)).unwrap(), Some(true));
    assert_eq!(schedule.periods_paid(), 2);
    assert_eq!(
        Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap(),
        schedule
    );
    assert_eq!(
        Schedule::new(date(768, 11, 9), Period::Days(0), Some(1)),
        None
    );
    let mut daily = Schedule::new(date(768, 12, 31), Period::Days(2), Some(1)).unwrap();
    assert_eq!(daily.take_due(date(769, 1, 2)).unwrap(), Some(true));
}

#[test]
fn one_record_preserves_both_parties_terms_and_arrears() {
    use std::collections::BTreeMap;
    let oats = Resource::Good(4);
    let mut carry = TermCarry::default();
    assert_eq!(carry.accrue(10_000_000, 10, false), Some(0));
    let direction = Direction {
        given_value: 0,
        value_ahead: 0,
        payer: 1,
        initial: OrderedBundle::default(),
        final_payment: BTreeMap::from([(oats, 10)]).into(),
        term: BTreeMap::from([(
            oats,
            TermItem {
                base_millionths: 10_000_000,
                arrears: 2,
                carry,
            },
        )])
        .into(),
        principal: OrderedBundle::default(),
        rate_pm: 10,
        term_due_once: true,
    };
    let contract = Contract {
        kind: "loan".into(),
        parties: [7, 9],
        start: 100,
        number: 41,
        schedule: Schedule::new(date(768, 11, 9), Period::Monthly, Some(12)).unwrap(),
        directions: vec![direction],
    };
    let loaded = Contract::from_bytes(&contract.to_bytes().unwrap()).unwrap();
    for party in [7, 9] {
        assert!(loaded.parties.contains(&party));
        assert_eq!(loaded.directions[0].term[&oats].arrears, 2);
        assert_eq!(loaded.directions[0].final_payment[&oats], 10);
        assert!(loaded.directions[0].term_due_once);
    }
    assert_eq!(loaded, contract);
    let mut book = ContractBook::default();
    assert_eq!(book.insert(contract.clone()), Some(1));
    let mut restored = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.for_pop(7).next(), restored.for_pop(9).next());
    restored.records.remove(&1);
    assert_eq!(
        restored.insert(contract),
        Some(2),
        "creation numbers are never reused"
    );
}

#[test]
fn bundle_preserves_declared_resource_order_across_reload() {
    let oats = Resource::Good(5);
    let barley = Resource::Good(1);
    let bundle = OrderedBundle::new(vec![
        BundleItem {
            resource: oats,
            value: 2_u64,
        },
        BundleItem {
            resource: barley,
            value: 1,
        },
    ])
    .unwrap();
    let restored = OrderedBundle::<u64>::from_bytes(&bundle.to_bytes().unwrap()).unwrap();
    assert_eq!(
        restored
            .iter()
            .map(|item| item.resource)
            .collect::<Vec<_>>(),
        vec![oats, barley]
    );
    assert!(
        OrderedBundle::new(vec![
            BundleItem {
                resource: oats,
                value: 1_u64
            },
            BundleItem {
                resource: oats,
                value: 2
            }
        ])
        .is_none()
    );
    let invalid = vec![
        BundleItem {
            resource: oats,
            value: 1_u64,
        },
        BundleItem {
            resource: oats,
            value: 2,
        },
    ]
    .to_bytes()
    .unwrap();
    assert!(OrderedBundle::<u64>::from_bytes(&invalid).is_err());
}

#[test]
fn partial_movement_preserves_credit_and_full_merge_rebinds_or_dissolves() {
    let record = |a, b| Contract {
        kind: "fixture".into(),
        parties: [a, b],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: Vec::new(),
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(400).unwrap());
    book.credit.insert(2, Credit::new(700).unwrap());
    assert_eq!(book.note_partial_arrival(1, 2, false), Some(()));
    assert_eq!(book.credit[&2].value(), 700);
    assert_eq!(book.note_partial_arrival(1, 4, true), Some(()));
    assert_eq!(book.credit[&4].value(), 400);
    book.credit.insert(5, Credit::new(900).unwrap());
    book.years.insert(
        5,
        CleanYear {
            owed: true,
            short: true,
        },
    );
    assert_eq!(book.form_arrival(1, 5), Some(()));
    assert_eq!(book.credit[&5].value(), 400);
    assert!(!book.years.contains_key(&5));
    book.insert(record(1, 2)).unwrap();
    book.insert(record(1, 3)).unwrap();
    assert_eq!(book.merge_full(1, 2, 2, 3), Some(()));
    assert_eq!(book.credit[&2].value(), 580);
    assert!(!book.credit.contains_key(&1));
    assert!(!book.records.contains_key(&1));
    assert_eq!(book.records[&2].parties, [2, 3]);
}

#[test]
fn merged_pop_exceeds_active_limit_on_its_own_side_newest_first() {
    let rules = crate::fixtures::shipped();
    let mut kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    kind.active_limits.insert("borrower".into(), 1);
    let mut book = ContractBook::default();
    let record = |lender, start| Contract {
        kind: "loan".into(),
        parties: [lender, 30],
        start,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
        directions: Vec::new(),
    };
    book.insert(record(10, 20)).unwrap();
    book.insert(record(20, 10)).unwrap();
    assert_eq!(
        book.merge_limit_ends(30, &[kind.clone()]),
        Some(vec![(1, 1)])
    );
    assert_eq!(book.merge_limit_ends(10, &[kind]), Some(Vec::new()));
    assert_eq!(book.merge_limit_ends(30, &[]), None);
}
