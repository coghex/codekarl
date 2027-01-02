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
fn initial_transfer_uses_the_declared_bundle_order() {
    #[derive(Clone)]
    struct Trace(Vec<Resource>);
    impl SettlementHost for Trace {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            self.0.push(resource);
            Ok(requested)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    impl InitialPaymentHost for Trace {
        fn can_receive(&self, _: u64, _: Resource, _: u64) -> Result<bool, &'static str> {
            Ok(true)
        }
    }
    let order = [Resource::Good(5), Resource::Good(1)];
    let record = Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(1)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::new(
                order
                    .into_iter()
                    .map(|resource| BundleItem { resource, value: 1 })
                    .collect(),
            )
            .unwrap(),
            final_payment: OrderedBundle::default(),
            term: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    };
    let record = Contract::from_bytes(&record.to_bytes().unwrap()).unwrap();
    let mut host = Trace(Vec::new());
    let mut book = ContractBook::default();
    assert_eq!(
        commit_initial(&mut book, &mut host, record, 2, None),
        Ok(Some(1))
    );
    assert_eq!(host.0, order);
}

#[test]
fn term_payments_follow_declared_order_after_reload() {
    #[derive(Clone)]
    struct Trace(Vec<Resource>);
    impl SettlementHost for Trace {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            self.0.push(resource);
            Ok(requested)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    let order = [Resource::Good(5), Resource::Good(1)];
    let term = OrderedBundle::new(
        order
            .into_iter()
            .map(|resource| BundleItem {
                resource,
                value: TermItem {
                    base_millionths: 1_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            })
            .collect(),
    )
    .unwrap();
    let contract = Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(1)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term,
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.insert(contract).unwrap();
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let mut host = Trace(Vec::new());
    assert_eq!(
        settlement_book::pay_due(&mut book, &mut host, date(768, 4, 1)).unwrap(),
        vec![1]
    );
    assert_eq!(host.0, order);
}

#[test]
fn closeout_and_successor_keep_the_declared_named_order() {
    #[derive(Clone)]
    struct Trace(Vec<Resource>);
    impl SettlementHost for Trace {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            self.0.push(resource);
            Ok(requested)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    impl CloseoutHost for Trace {
        fn substitutable(&self) -> Vec<Resource> {
            Vec::new()
        }
        fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
            Ok(0)
        }
    }
    let order = [Resource::Good(5), Resource::Good(1)];
    let direction = Direction {
        given_value: 0,
        value_ahead: 0,
        payer: 0,
        initial: OrderedBundle::default(),
        final_payment: OrderedBundle::new(
            order
                .into_iter()
                .map(|resource| BundleItem { resource, value: 1 })
                .collect(),
        )
        .unwrap(),
        term: OrderedBundle::default(),
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    let mut trace = Trace(Vec::new());
    let closed = close_direction(&mut trace, 1, 2, &direction, false).unwrap();
    assert_eq!(trace.0, order);
    assert_eq!(closed.resources, order);
    assert_eq!(closed.outcome, DebtResolution::Paid);
    let principal = OrderedBundle::new(
        order
            .into_iter()
            .map(|resource| BundleItem {
                resource,
                value: PrincipalPart {
                    millionths: 1_000_000,
                    rounded: false,
                },
            })
            .collect(),
    )
    .unwrap();
    let loan = successor_loan(2, 1, date(768, 4, 1), principal, 10, 12).unwrap();
    assert_eq!(
        loan.directions[0]
            .term
            .iter()
            .map(|item| item.resource)
            .collect::<Vec<_>>(),
        order
    );
    assert_eq!(
        loan.directions[0]
            .principal
            .iter()
            .map(|item| item.resource)
            .collect::<Vec<_>>(),
        order
    );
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

#[test]
fn saved_movement_checks_charge_the_moved_side_after_rebinding() {
    let rules = crate::fixtures::shipped();
    let mut kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    kind.range_m = Some(100);
    let mut book = ContractBook::default();
    book.credit.insert(20, Credit::new(400).unwrap());
    book.credit.insert(30, Credit::new(700).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [10, 20],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
        directions: Vec::new(),
    })
    .unwrap();
    let places = std::collections::BTreeMap::from([(10, "old-lender".into())]);
    book.note_movement(20, 30, "new-home", &places).unwrap();
    book.merge_full(20, 30, 1, 1).unwrap();
    let loaded = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    let nearby = |distance_m| {
        std::collections::BTreeMap::from([(
            "new-home".into(),
            vec![crate::NearbyPlace {
                id: "old-lender".into(),
                distance_m,
            }],
        )])
    };
    assert_eq!(
        pending_forced_ends(&loaded, &[kind.clone()], &nearby(100)).unwrap(),
        Vec::new()
    );
    assert_eq!(
        pending_forced_ends(&loaded, &[kind], &nearby(101)).unwrap(),
        vec![(1, 1)]
    );
    let unlimited = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    assert!(
        pending_forced_ends(&loaded, &[unlimited], &std::collections::BTreeMap::new())
            .unwrap()
            .is_empty()
    );
}
