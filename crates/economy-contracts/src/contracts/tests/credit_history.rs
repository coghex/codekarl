//! Opening credit, clean-year rewards, losses, and write-offs.

use super::*;

#[test]
fn zero_per_mille_shortfall_still_prevents_clean_year_credit_after_arrears_clear() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallet(u64);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let paid = self.0.min(requested);
            self.0 -= paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    let oats = Resource::Good(0);
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.begin_year(768).unwrap();
    let record = Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(2)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 0,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            term: BTreeMap::from([(
                oats,
                TermItem {
                    base_millionths: 100_000_000,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            principal: OrderedBundle::default(),
            rate_pm: 1000,
            term_due_once: false,
        }],
    };
    let id = book.insert(record).unwrap();
    let mut wallet = Wallet(99);
    settlement_book::pay_due(&mut book, &mut wallet, date(768, 11, 1)).unwrap();
    assert_eq!(book.credit[&1].value(), 500);
    assert_eq!(
        book.years[&1],
        CleanYear {
            owed: true,
            short: true
        }
    );
    wallet.0 = 101;
    settlement_book::pay_due(&mut book, &mut wallet, date(768, 12, 1)).unwrap();
    assert_eq!(book.records[&id].directions[0].term[&oats].arrears, 0);
    let mut book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    book.begin_year(769).unwrap();
    assert_eq!(book.credit[&1].value(), 500);
    assert!(book.years.is_empty());
}

#[test]
fn zero_per_mille_write_off_still_marks_the_year_short() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallet(u64);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            if resource == Resource::Good(0) {
                return Ok(0);
            }
            let paid = self.0.min(requested);
            self.0 -= paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
            Ok(if resource == Resource::Good(0) {
                1_000_000_000_000_000
            } else {
                999_999_999_000_000
            })
        }
    }
    impl CloseoutHost for Wallet {
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Good(0), Resource::Good(1)]
        }
        fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
            Ok(if resource == Resource::Good(1) {
                self.0
            } else {
                0
            })
        }
    }
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.begin_year(768).unwrap();
    let loan = successor_loan(
        2,
        1,
        date(768, 1, 1),
        BTreeMap::from([(
            Resource::Good(0),
            PrincipalPart {
                millionths: 1_000_000,
                rounded: false,
            },
        )])
        .into(),
        10,
        12,
    )
    .unwrap();
    let id = book.insert(loan).unwrap();
    let mut wallet = Wallet(1);
    settlement_book::close_records(&mut book, &mut wallet, date(768, 12, 1), &[id], 10, 12)
        .unwrap();
    assert_eq!(wallet.0, 0);
    assert_eq!(book.credit[&1].value(), 500);
    assert_eq!(
        book.years[&1],
        CleanYear {
            owed: true,
            short: true
        }
    );
    assert!(book.records.is_empty());
    book.begin_year(769).unwrap();
    assert_eq!(book.credit[&1].value(), 500);
}

#[test]
fn opening_credit_is_seeded_stable_and_within_each_type_range() {
    for (low, high) in [(600, 800), (550, 750), (250, 650), (150, 450)] {
        let values: Vec<_> = (0..40)
            .map(|seed| {
                opening_credit(seed, "ailech", 4, [low, high])
                    .unwrap()
                    .value()
            })
            .collect();
        assert!(values.iter().all(|value| (low..=high).contains(value)));
        assert!(values.iter().any(|value| *value != values[0]));
        assert_eq!(
            opening_credit(7, "ailech", 4, [low, high]),
            opening_credit(7, "ailech", 4, [low, high])
        );
    }
}

#[test]
fn january_stage_awards_the_previous_year_before_new_due_payments() {
    use std::collections::BTreeMap;
    let rules = crate::fixtures::rules();
    let oats = crate::fixtures::good(&rules, "oats");
    let mut payer = crate::fixtures::place(&rules, 1);
    payer.id = "payer".into();
    payer.pops[0].id = 11;
    payer.pops[0].stock[oats] = 2;
    let mut receiver = crate::fixtures::place(&rules, 1);
    receiver.id = "receiver".into();
    receiver.pops[0].id = 22;
    let mut state = crate::fixtures::world(vec![payer, receiver]);
    state.contracts.credit.insert(11, Credit::new(500).unwrap());
    ck_economy::internal::contract_tests::set_year(&mut state.contracts, Some(768));
    state.contracts.years.insert(
        11,
        CleanYear {
            owed: true,
            short: false,
        },
    );
    let resource = Resource::Good(u32::try_from(oats).unwrap());
    state
        .contracts
        .insert(Contract {
            kind: "fixture".into(),
            parties: [11, 22],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 12, 1), Period::Monthly, Some(2)).unwrap(),
            directions: vec![Direction {
                given_value: 0,
                value_ahead: 0,
                payer: 0,
                initial: OrderedBundle::default(),
                final_payment: OrderedBundle::default(),
                term: BTreeMap::from([(
                    resource,
                    TermItem {
                        base_millionths: 1_000_000,
                        arrears: 0,
                        carry: TermCarry::default(),
                    },
                )])
                .into(),
                principal: OrderedBundle::default(),
                rate_pm: 1000,
                term_due_once: false,
            }],
        })
        .unwrap();
    run_due_and_close_stage(&rules, &mut state, date(769, 1, 1), &BTreeMap::new()).unwrap();
    assert_eq!(state.contracts.credit[&11].value(), 505);
    assert_eq!(
        state.contracts.years[&11],
        CleanYear {
            owed: true,
            short: false
        }
    );
    assert_eq!(state.places[1].pops[0].stock[oats], 1);
}
