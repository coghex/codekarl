//! Saved contract records, bundle order, and party rebinding.

use super::*;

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
