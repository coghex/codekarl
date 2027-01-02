//! Maturity, forced closeout, rounding, and successor obligations.

use super::*;

#[test]
fn successor_books_each_named_good_down_once_and_marks_rounding() {
    assert_eq!(base_from_value(1, 3), Some(333_333));
    assert_eq!(base_from_value(1, 128), Some(7_813));
    let parts = book_principal(&[1_000_000, 1_000_000], 1, 13).unwrap();
    assert_eq!(rounding_tolerance(&parts, &[7000, 6000]), Some(13_000));
    assert_eq!(
        parts,
        vec![
            PrincipalPart {
                millionths: 76_923,
                rounded: true
            };
            2
        ]
    );
    assert_eq!(
        book_principal(&[1_000_000], 1, 1_000_000),
        Some(vec![PrincipalPart {
            millionths: 1,
            rounded: false
        }])
    );
    assert_eq!(
        book_principal(&[1_000_000, 1_000_000], 1, 1_000_001)
            .unwrap()
            .iter()
            .map(|part| part.millionths)
            .sum::<u128>(),
        0
    );
}

#[test]
fn stage_prices_use_the_current_member_or_the_absent_goods_base() {
    let rules = crate::fixtures::rules();
    let mut place = crate::fixtures::place(&rules, 1);
    let oats = crate::fixtures::good(&rules, "oats");
    let barley = crate::fixtures::good(&rules, "barley");
    assert_eq!(
        contract_price_milli(&rules, &place, oats),
        Some(rules.goods[oats].base_price * 1000)
    );
    place.market.0.insert(
        u32::try_from(oats).unwrap(),
        crate::good_market::Entry {
            price_milli: 105_000,
            month_opening_milli: 100_000,
            drift_carry: 0,
            absent_days: 0,
            present_today: true,
        },
    );
    assert_eq!(contract_price_milli(&rules, &place, oats), Some(105_000));
    assert_eq!(
        contract_price_milli(&rules, &place, barley),
        Some(rules.goods[barley].base_price * 1000)
    );
    assert_eq!(quantity_value(1_000_000, 105_000), Some(105_000_000_000));
}

#[test]
fn closeout_and_maturity_use_the_booked_principal_and_zero_check() {
    let missing = [1_000_000, 1_000_000];
    let prices = [7000, 6000];
    let close = resolve_debt(&missing, &prices, 1_000_000_000, 13_000_000_000, None).unwrap();
    let DebtResolution::Successor { principal, loss_pm } = close else {
        panic!("expected successor");
    };
    assert_eq!(loss_pm, 7);
    assert_eq!(
        principal,
        vec![
            PrincipalPart {
                millionths: 76_923,
                rounded: true
            };
            2
        ]
    );
    assert_eq!(
        resolve_debt(
            &[76_923, 76_923],
            &prices,
            999_999_000,
            999_999_000,
            Some(6_000_000_000)
        ),
        Some(DebtResolution::WrittenOff { loss_pm: 100 })
    );
    assert_eq!(
        resolve_debt(
            &missing,
            &[1_000_000_000, 1000],
            1_000_000_000,
            1_000_001_000_000_000,
            Some(1_000_000_000)
        ),
        Some(DebtResolution::WrittenOff { loss_pm: 0 })
    );
    assert_eq!(
        resolve_debt(&missing, &prices, 0, 13_000_000_000, Some(6_000_000_000)),
        Some(DebtResolution::Paid)
    );
}

#[test]
fn tiny_unrounded_and_renewed_remainders_book_exactly() {
    assert_eq!(
        resolve_debt(
            &[1_000_000],
            &[1_000_000],
            1_000_000,
            1_000_000_000_000,
            None
        ),
        Some(DebtResolution::Successor {
            principal: vec![PrincipalPart {
                millionths: 1,
                rounded: false
            }],
            loss_pm: 0
        })
    );
    assert_eq!(
        resolve_debt(
            &[1_000_000],
            &[3_000_000],
            1_000_000,
            3_000_000_000_000,
            None
        ),
        Some(DebtResolution::WrittenOff { loss_pm: 0 })
    );
    assert_eq!(
        resolve_debt(
            &[1_000_000],
            &[3_000_000],
            1_000_000_000,
            3_000_000_000_000,
            None
        ),
        Some(DebtResolution::Successor {
            principal: vec![PrincipalPart {
                millionths: 333,
                rounded: true
            }],
            loss_pm: 0
        })
    );
    assert_eq!(
        resolve_debt(
            &[1_000_000, 1_000_000],
            &[7000, 6000],
            7_000_000_000,
            13_000_000_000,
            Some(6_000_000_000)
        ),
        Some(DebtResolution::Renewal {
            principal: vec![
                PrincipalPart {
                    millionths: 538_461,
                    rounded: true
                };
                2
            ]
        })
    );
}

#[test]
fn substitute_tolerance_never_applies_before_arrears_are_covered() {
    let barley = Substitute {
        good: 0,
        units: 2,
        unit_value: 6_000_000_000,
    };
    let payment = allocate_substitutes(0, 13_000_000_000, 0, &[barley]).unwrap();
    assert_eq!(
        (payment.taken, payment.principal_left),
        (vec![(0, 2)], 1_000_000_000)
    );
    let single = Substitute {
        good: 1,
        units: 1,
        unit_value: 1_000_000_000,
    };
    let paid = allocate_substitutes(0, 999_999_000, 13_000, &[single]).unwrap();
    assert_eq!(
        (paid.taken, paid.principal_left, paid.overpaid),
        (vec![(1, 1)], 0, 1000)
    );
    let blocked = allocate_substitutes(999_999_000, 0, 13_000, &[single]).unwrap();
    assert!(blocked.taken.is_empty());
    assert_eq!(blocked.arrears_left, 999_999_000);
    let mixed = allocate_substitutes(500_000_000, 499_999_000, 13_000, &[single]).unwrap();
    assert!(
        mixed.taken.is_empty(),
        "tolerance cannot cover interest arrears"
    );
}

#[test]
fn forced_forfeit_and_close_out_are_atomic() {
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct Empty;
    impl SettlementHost for Empty {
        fn transfer(&mut self, _: u64, _: u64, _: Resource, _: u64) -> Result<u64, &'static str> {
            Err("unexpected transfer")
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Err("unexpected value")
        }
    }
    impl CloseoutHost for Empty {
        fn substitutable(&self) -> Vec<Resource> {
            Vec::new()
        }
        fn available(&self, _: u64, _: Resource) -> Result<u64, &'static str> {
            Ok(0)
        }
    }
    let rules = crate::fixtures::shipped();
    let mut kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    kind.forced_end = [ForcedEnd::Forfeit, ForcedEnd::CloseOut];
    let mut book = ContractBook::default();
    let record = || Contract {
        kind: "loan".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(2)).unwrap(),
        directions: Vec::new(),
    };
    book.insert(record()).unwrap();
    book.insert(record()).unwrap();
    let before = book.clone();
    let mut host = Empty;
    assert!(
        settlement_book::end_forced(
            &mut book,
            &mut host,
            date(768, 2, 1),
            &[(1, 0), (2, 2)],
            &[kind.clone()],
            10,
            12
        )
        .is_err()
    );
    assert_eq!(book, before);
    settlement_book::end_forced(
        &mut book,
        &mut host,
        date(768, 2, 1),
        &[(2, 1), (1, 0)],
        &[kind],
        10,
        12,
    )
    .unwrap();
    assert!(book.records.is_empty());
}

#[test]
fn forced_end_uses_the_charged_sides_consequence() {
    #[derive(Clone)]
    struct Herds([u64; 2]);
    impl SettlementHost for Herds {
        fn transfer(
            &mut self,
            payer: u64,
            receiver: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let from = usize::try_from(payer - 1).map_err(|_| "invalid payer")?;
            let to = usize::try_from(receiver - 1).map_err(|_| "invalid receiver")?;
            let paid = self.0[from].min(requested);
            self.0[from] -= paid;
            self.0[to] += paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
        }
    }
    impl CloseoutHost for Herds {
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Herd(0)]
        }
        fn available(&self, payer: u64, _: Resource) -> Result<u64, &'static str> {
            Ok(self.0[usize::try_from(payer - 1).map_err(|_| "invalid payer")?])
        }
    }
    let rules = crate::fixtures::shipped();
    let mut kind = rules
        .contract_kinds
        .iter()
        .find(|kind| kind.id == "loan")
        .unwrap()
        .clone();
    kind.id = "fief".into();
    kind.forced_end = [ForcedEnd::Forfeit, ForcedEnd::CloseOut];
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "fief".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 1, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            term: OrderedBundle::default(),
            final_payment: std::collections::BTreeMap::from([(Resource::Herd(0), 10)]).into(),
            principal: OrderedBundle::default(),
            rate_pm: 0,
            term_due_once: false,
        }],
    })
    .unwrap();
    let mut forfeit_book = book.clone();
    let mut kept = Herds([0, 10]);
    settlement_book::end_forced(
        &mut forfeit_book,
        &mut kept,
        date(768, 2, 1),
        &[(1, 0)],
        &[kind.clone()],
        10,
        12,
    )
    .unwrap();
    assert_eq!(kept.0, [0, 10]);
    let mut returned = Herds([0, 10]);
    settlement_book::end_forced(
        &mut book,
        &mut returned,
        date(768, 2, 1),
        &[(1, 1)],
        &[kind],
        10,
        12,
    )
    .unwrap();
    assert_eq!(returned.0, [10, 0]);
}

#[test]
fn closeout_named_pass_pays_arrears_before_fractional_principal() {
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
    let mut wallet = Wallet(6);
    let result = pay_named_closeout(
        &mut wallet,
        1,
        2,
        &BTreeMap::from([(oats, 3)]).into(),
        &BTreeMap::from([(
            oats,
            PrincipalPart {
                millionths: 4_500_000,
                rounded: true,
            },
        )])
        .into(),
    )
    .unwrap();
    assert_eq!(wallet.0, 0);
    assert_eq!(result.due_value, 7_500_000_000);
    assert_eq!(result.arrears[&oats], 0);
    assert_eq!(
        result.principal[&oats],
        PrincipalPart {
            millionths: 1_500_000,
            rounded: true
        }
    );
}

#[test]
fn closeout_substitutes_transfer_highest_value_first_without_erasing_debt() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallet(BTreeMap<Resource, u64>);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let amount = self.0.entry(resource).or_default();
            let paid = (*amount).min(requested);
            *amount -= paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
            Ok(match resource {
                Resource::Good(0) => 7_000_000_000,
                _ => 6_000_000_000,
            })
        }
    }
    impl CloseoutHost for Wallet {
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Good(0), Resource::Good(1)]
        }
        fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
            Ok(*self.0.get(&resource).unwrap_or(&0))
        }
    }
    let mut wallet = Wallet(BTreeMap::from([(Resource::Good(1), 3)]));
    let claim = NamedRemainder {
        arrears: OrderedBundle::default(),
        principal: BTreeMap::from([
            (
                Resource::Good(0),
                PrincipalPart {
                    millionths: 1_000_000,
                    rounded: false,
                },
            ),
            (
                Resource::Good(1),
                PrincipalPart {
                    millionths: 1_000_000,
                    rounded: false,
                },
            ),
        ])
        .into(),
        due_value: 13_000_000_000,
    };
    let paid = pay_substitutes(&mut wallet, 1, 2, &claim).unwrap();
    assert_eq!(paid.taken, vec![(1, 2)]);
    assert_eq!(paid.principal_left, 1_000_000_000);
    assert_eq!(wallet.0[&Resource::Good(1)], 1);
}

#[test]
fn forced_successor_books_fractional_principal_without_an_initial_payment() {
    use std::collections::BTreeMap;
    let oats = Resource::Good(0);
    let principal = BTreeMap::from([(
        oats,
        PrincipalPart {
            millionths: 76_923,
            rounded: true,
        },
    )]);
    let loan = successor_loan(2, 1, date(768, 11, 1), principal.clone().into(), 10, 12).unwrap();
    assert_eq!(loan.parties, [2, 1]);
    assert_eq!(loan.directions[0].payer, 1);
    assert!(loan.directions[0].initial.is_empty());
    assert_eq!(loan.directions[0].principal, principal.into());
    assert_eq!(loan.directions[0].term[&oats].base_millionths, 76_923);
    assert_eq!(loan.directions[0].rate_pm, 10);
    assert!(successor_loan(2, 1, date(768, 11, 1), OrderedBundle::default(), 10, 12).is_none());
}

#[test]
fn close_direction_transfers_substitutes_then_books_the_exact_remainder() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallet(BTreeMap<Resource, u64>);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            _: u64,
            _: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let stock = self.0.entry(resource).or_default();
            let paid = (*stock).min(requested);
            *stock -= paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
            Ok(if resource == Resource::Good(0) {
                7_000_000_000
            } else {
                6_000_000_000
            })
        }
    }
    impl CloseoutHost for Wallet {
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Good(0), Resource::Good(1), Resource::Good(2)]
        }
        fn available(&self, _: u64, resource: Resource) -> Result<u64, &'static str> {
            Ok(*self.0.get(&resource).unwrap_or(&0))
        }
    }
    let mut wallet = Wallet(BTreeMap::from([(Resource::Good(2), 3)]));
    let direction = Direction {
        given_value: 0,
        value_ahead: 0,
        payer: 0,
        initial: OrderedBundle::default(),
        term: OrderedBundle::default(),
        final_payment: BTreeMap::from([(Resource::Good(0), 1), (Resource::Good(1), 1)]).into(),
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    let closed = close_direction(&mut wallet, 1, 2, &direction, false).unwrap();
    assert_eq!(wallet.0[&Resource::Good(2)], 1);
    assert_eq!(closed.paid_value, 12_000_000_000);
    assert_eq!(closed.resources, vec![Resource::Good(0), Resource::Good(1)]);
    assert_eq!(
        closed.outcome,
        DebtResolution::Successor {
            principal: vec![
                PrincipalPart {
                    millionths: 76_923,
                    rounded: true
                };
                2
            ],
            loss_pm: 7
        }
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "The witness checks two opposite obligations and an initial-only direction together."
)]
fn closing_credits_each_direction_and_excludes_initial_only_payment() {
    use std::collections::BTreeMap;
    #[derive(Clone)]
    struct Wallet(BTreeMap<(u64, Resource), u64>);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            payer: u64,
            receiver: u64,
            resource: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let stock = self.0.entry((payer, resource)).or_default();
            let paid = (*stock).min(requested);
            *stock -= paid;
            *self.0.entry((receiver, resource)).or_default() += paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, resource: Resource) -> Result<u128, &'static str> {
            Ok(if resource == Resource::Good(0) {
                7_000_000_000
            } else {
                6_000_000_000
            })
        }
    }
    impl CloseoutHost for Wallet {
        fn completion_context(&self, _: u64) -> Result<Option<(u64, FoodReference)>, &'static str> {
            Ok(Some((
                1,
                FoodReference {
                    price_milli: 6_000,
                    kcal: 72_000,
                },
            )))
        }
        fn substitutable(&self) -> Vec<Resource> {
            vec![Resource::Good(0), Resource::Good(1), Resource::Good(2)]
        }
        fn available(&self, payer: u64, resource: Resource) -> Result<u64, &'static str> {
            Ok(*self.0.get(&(payer, resource)).unwrap_or(&0))
        }
    }
    let mut assets = Wallet(BTreeMap::from([
        ((1, Resource::Good(2)), 3),
        ((2, Resource::Good(0)), 1),
    ]));
    let direction = |payer, final_payment| Direction {
        given_value: 0,
        value_ahead: 0,
        payer,
        initial: OrderedBundle::default(),
        term: OrderedBundle::default(),
        final_payment,
        principal: OrderedBundle::default(),
        rate_pm: 0,
        term_due_once: false,
    };
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    let initial_only = Direction {
        initial: OrderedBundle::new(vec![BundleItem {
            resource: Resource::Good(0),
            value: 1,
        }])
        .unwrap(),
        ..direction(1, OrderedBundle::default())
    };
    let no_whole_term = Direction {
        term: BTreeMap::from([(
            Resource::Good(1),
            TermItem {
                base_millionths: 1,
                arrears: 0,
                carry: TermCarry::default(),
            },
        )])
        .into(),
        ..direction(1, OrderedBundle::default())
    };
    let record = Contract {
        kind: "fixture".into(),
        parties: [1, 2],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
        directions: vec![
            direction(
                0,
                BTreeMap::from([(Resource::Good(0), 1), (Resource::Good(1), 1)]).into(),
            ),
            direction(1, BTreeMap::from([(Resource::Good(0), 1)]).into()),
            initial_only,
            no_whole_term,
        ],
    };
    let id = book.insert(record).unwrap();
    settlement_book::close_records(&mut book, &mut assets, date(768, 11, 1), &[id], 10, 12)
        .unwrap();
    assert_eq!(book.credit[&1].value(), 493);
    assert_eq!(book.credit[&2].value(), 520);
    assert_eq!(
        book.years[&1],
        CleanYear {
            owed: true,
            short: true
        }
    );
    assert_eq!(
        book.years[&2],
        CleanYear {
            owed: true,
            short: false
        }
    );
    assert_eq!(book.records.len(), 1);
    let loan = book.records.values().next().unwrap();
    assert_eq!(loan.parties, [2, 1]);
    assert!(loan.directions[0].initial.is_empty());

    // The last term is due before either direction closes.  The cow paid
    // in the second direction cannot fund the first direction's close-out.
    let mut assets = Wallet(BTreeMap::from([
        ((1, Resource::Good(2)), 1),
        ((2, Resource::Good(0)), 1),
    ]));
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    let mut oat_term = direction(0, OrderedBundle::default());
    oat_term.term = BTreeMap::from([(
        Resource::Good(1),
        TermItem {
            base_millionths: 2_000_000,
            arrears: 0,
            carry: TermCarry::default(),
        },
    )])
    .into();
    oat_term.rate_pm = 1000;
    let id = book
        .insert(Contract {
            kind: "fixture".into(),
            parties: [1, 2],
            start: 0,
            number: 0,
            schedule: Schedule::new(date(768, 10, 1), Period::Monthly, Some(1)).unwrap(),
            directions: vec![
                oat_term,
                direction(1, BTreeMap::from([(Resource::Good(0), 1)]).into()),
            ],
        })
        .unwrap();
    let closing = settlement_book::pay_due(&mut book, &mut assets, date(768, 11, 1)).unwrap();
    assert_eq!(closing, vec![id]);
    assert_eq!(
        book.records[&id].directions[0].term[&Resource::Good(1)].arrears,
        2
    );
    settlement_book::close_records(&mut book, &mut assets, date(768, 11, 1), &closing, 10, 12)
        .unwrap();
    assert_eq!(assets.0[&(1, Resource::Good(0))], 1);
    assert_eq!(assets.0[&(2, Resource::Good(2))], 1);
    assert_eq!(book.records.len(), 1);
    assert_eq!(book.records.values().next().unwrap().parties, [2, 1]);
    assert_eq!(book.credit[&1].value(), 400);
    assert_eq!(book.credit[&2].value(), 520);
}
