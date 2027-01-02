//! Loan dates, repeats, and fractional instalments.

use super::*;

#[test]
fn monthly_first_due_respects_one_month_and_year_end() {
    assert_eq!(first_monthly_due(date(768, 11, 1)), Some(date(768, 12, 1)));
    assert_eq!(first_monthly_due(date(768, 11, 9)), Some(date(769, 1, 1)));
    assert_eq!(next_monthly_due(date(768, 12, 1)), Some(date(769, 1, 1)));
    assert_eq!(first_monthly_due(date(9999, 12, 1)), None);
    assert_eq!(first_monthly_due(date(768, 2, 30)), None);
}

#[test]
fn interest_carry_survives_reload_and_rounds_only_at_the_end() {
    let mut carry = TermCarry::default();
    let mut paid = 0;
    for _ in 0..6 {
        paid += carry.accrue(10_000_000, 10, false).unwrap();
    }
    carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
    for period in 6..12 {
        paid += carry.accrue(10_000_000, 10, period == 11).unwrap();
    }
    assert_eq!(paid, 1);
    assert_eq!(carry, TermCarry::default());
    let mut half = TermCarry::default();
    assert_eq!(half.accrue(1_000_000, 500, true), Some(1));
    assert!(TermCarry::from_bytes(&1_000_000_000_u32.to_le_bytes()).is_err());
}

#[test]
fn opening_loan_replay_preserves_the_next_due_and_carry() {
    let mut schedule = Schedule::new(date(768, 4, 1), Period::Monthly, Some(12)).unwrap();
    let mut carry = TermCarry::default();
    let mut deemed_paid = 0;
    for month in 5..=10 {
        assert_eq!(schedule.take_due(date(768, month, 1)), Ok(Some(false)));
        deemed_paid += carry.accrue(40_000_000, 10, false).unwrap();
    }
    assert_eq!(deemed_paid, 2);
    assert_eq!(carry.remainder_billionths, 400_000_000);
    schedule = Schedule::from_bytes(&schedule.to_bytes().unwrap()).unwrap();
    carry = TermCarry::from_bytes(&carry.to_bytes().unwrap()).unwrap();
    assert_eq!(schedule.take_due(date(768, 11, 1)), Ok(Some(false)));
    assert_eq!(carry.accrue(40_000_000, 10, false), Some(0));
    assert_eq!(carry.remainder_billionths, 800_000_000);
    assert_eq!(schedule.take_due(date(768, 12, 1)), Ok(Some(false)));
    assert_eq!(carry.accrue(40_000_000, 10, false), Some(1));
    assert_eq!(carry.remainder_billionths, 200_000_000);
}

#[test]
fn fully_paid_loan_credits_only_the_borrower_and_low_credit_can_renew() {
    #[derive(Clone)]
    struct Wallet([u64; 2]);
    impl SettlementHost for Wallet {
        fn transfer(
            &mut self,
            payer: u64,
            receiver: u64,
            _: Resource,
            requested: u64,
        ) -> Result<u64, &'static str> {
            let from = usize::try_from(payer - 1).map_err(|_| "bad payer")?;
            let to = usize::try_from(receiver - 1).map_err(|_| "bad receiver")?;
            let paid = self.0[from].min(requested);
            self.0[from] -= paid;
            self.0[to] += paid;
            Ok(paid)
        }
        fn unit_value(&self, _: u64, _: Resource) -> Result<u128, &'static str> {
            Ok(1_000_000_000)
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
            vec![Resource::Good(0)]
        }
        fn available(&self, payer: u64, _: Resource) -> Result<u64, &'static str> {
            Ok(self.0[usize::try_from(payer - 1).map_err(|_| "bad payer")?])
        }
    }
    let principal = OrderedBundle::new(vec![BundleItem {
        resource: Resource::Good(0),
        value: PrincipalPart {
            millionths: 10_000_000,
            rounded: false,
        },
    }])
    .unwrap();
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(500).unwrap());
    book.insert(successor_loan(1, 2, date(767, 12, 1), principal.clone(), 10, 12).unwrap())
        .unwrap();
    let mut wallet = Wallet([0, 11]);
    for month in 1..=12 {
        let today = date(768, month, 1);
        let closing = settlement_book::pay_due(&mut book, &mut wallet, today).unwrap();
        if month == 10 {
            assert_eq!(book.records[&1].directions[0].given_value, 1_000_000_000);
            book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
            assert_eq!(book.records[&1].directions[0].given_value, 1_000_000_000);
        }
        settlement_book::close_records(&mut book, &mut wallet, today, &closing, 10, 12).unwrap();
    }
    assert_eq!(wallet.0, [11, 0]);
    assert_eq!(book.credit[&1].value(), 500);
    assert_eq!(book.credit[&2].value(), 520);
    assert!(book.records.is_empty());

    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.credit.insert(2, Credit::new(100).unwrap());
    book.insert(successor_loan(1, 2, date(768, 1, 1), principal, 0, 1).unwrap())
        .unwrap();
    let mut empty = Wallet([0, 0]);
    let closing = settlement_book::pay_due(&mut book, &mut empty, date(768, 2, 1)).unwrap();
    settlement_book::close_records(&mut book, &mut empty, date(768, 2, 1), &closing, 10, 12)
        .unwrap();
    assert_eq!(book.credit[&2].value(), 50);
    assert_eq!(book.records.len(), 1);
    assert_eq!(book.records.values().next().unwrap().parties, [1, 2]);
}

#[test]
fn fractional_base_carries_in_billionths_without_early_payment() {
    let mut carry = TermCarry::default();
    for _ in 0..150 {
        assert_eq!(carry.accrue(333_333, 20, false), Some(0));
    }
    assert_eq!(carry.remainder_billionths, 999_999_000);
    assert_eq!(carry.accrue(333_333, 20, false), Some(1));
    let mut delayed = TermCarry::default();
    for _ in 0..3 {
        assert_eq!(delayed.accrue(33_333_333, 10, false), Some(0));
    }
    assert_eq!(delayed.accrue(33_333_333, 10, false), Some(1));
}

#[test]
fn booked_principal_does_not_bring_an_instalment_or_last_half_unit_forward() {
    let nearly_hundred =
        book_principal(&[101_000_000], 199_999_999_000_000, 202_000_000_000_000).unwrap();
    assert_eq!(
        nearly_hundred[0],
        PrincipalPart {
            millionths: 99_999_999,
            rounded: true
        }
    );
    let mut monthly = TermCarry::default();
    assert_eq!(
        monthly.accrue(nearly_hundred[0].millionths, 10, false),
        Some(0)
    );
    assert_eq!(monthly.remainder_billionths, 999_999_990);
    assert_eq!(
        monthly.accrue(nearly_hundred[0].millionths, 10, false),
        Some(1)
    );
    assert_eq!(monthly.remainder_billionths, 999_999_980);

    let half = book_principal(&[5_000_000], 25_000_001_000_000, 30_000_000_000_000).unwrap();
    assert_eq!(
        half[0],
        PrincipalPart {
            millionths: 4_166_666,
            rounded: true
        }
    );
    let mut carry = TermCarry::default();
    for _ in 0..11 {
        assert_eq!(carry.accrue(half[0].millionths, 10, false), Some(0));
    }
    assert_eq!(carry.accrue(half[0].millionths, 10, true), Some(0));
}

#[test]
fn delayed_fractional_instalment_falls_short_on_the_actual_due_day() {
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
            Ok(3_000_000_000)
        }
    }
    let resource = Resource::Good(0);
    let mut book = ContractBook::default();
    book.credit.insert(1, Credit::new(500).unwrap());
    book.insert(Contract {
        kind: "loan".into(),
        parties: [2, 1],
        start: 0,
        number: 0,
        schedule: Schedule::new(date(768, 3, 1), Period::Monthly, Some(12)).unwrap(),
        directions: vec![Direction {
            given_value: 0,
            value_ahead: 0,
            payer: 1,
            initial: OrderedBundle::default(),
            final_payment: OrderedBundle::default(),
            principal: OrderedBundle::default(),
            rate_pm: 10,
            term: std::collections::BTreeMap::from([(
                resource,
                TermItem {
                    base_millionths: 33_333_333,
                    arrears: 0,
                    carry: TermCarry::default(),
                },
            )])
            .into(),
            term_due_once: false,
        }],
    })
    .unwrap();
    let mut wallet = Wallet(1);
    for month in 4..=6 {
        settlement_book::pay_due(&mut book, &mut wallet, date(768, month, 1)).unwrap();
    }
    assert_eq!(wallet.0, 1);
    assert_eq!(
        book.records[&1].directions[0].term[&resource]
            .carry
            .remainder_billionths,
        999_999_990
    );
    book = ContractBook::from_bytes(&book.to_bytes().unwrap()).unwrap();
    wallet.0 = 0;
    settlement_book::pay_due(&mut book, &mut wallet, date(768, 7, 1)).unwrap();
    assert_eq!(book.records[&1].directions[0].term[&resource].arrears, 1);
    assert_eq!(book.credit[&1].value(), 450);
}
